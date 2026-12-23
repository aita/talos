//! Recursive-descent parser.

use crate::ast::*;
use crate::lexer::{Tok, Token};
use num_bigint::BigUint;
use num_traits::{One, Zero};
use std::collections::HashSet;

#[derive(Debug)]
pub struct ParseError {
    pub loc: Loc,
    pub msg: String,
}

type R<T> = Result<T, ParseError>;

#[path = "parser_sva.rs"]
mod sva;
#[path = "parser_checker.rs"]
mod checker;
#[path = "parser_config.rs"]
mod config;
#[path = "parser_cover.rs"]
mod cover;
#[path = "parser_specify.rs"]
mod specify;
#[path = "parser_rand.rs"]
mod rand;
#[path = "parser_std.rs"]
mod std_check;
#[path = "parser_recover.rs"]
mod recover;
use recover::Level;

pub fn parse_number(loc: Loc, text: &str) -> R<Num> {
    let text: String = text.chars().filter(|c| *c != '_').collect();
    let err = |m: String| ParseError { loc, msg: m };
    match text.find('\'') {
        None => {
            let v = BigUint::parse_bytes(text.as_bytes(), 10).ok_or_else(|| err(format!("bad number {}", text)))?;
            // a signed decimal literal needs a sign bit above its value
            let w = std::cmp::max(32, v.bits() as u32 + (v.bits() >= 32) as u32);
            Ok(Num { size: None, signed: true, a: v, b: BigUint::zero(), width: w, fill: None })
        }
        Some(q) => {
            let size_s = &text[..q];
            let rest = &text[q + 1..];
            if size_s.is_empty() && rest.len() == 1 && "01xXzZ".contains(rest) {
                return Ok(Num {
                    size: None,
                    signed: false,
                    a: BigUint::zero(),
                    b: BigUint::zero(),
                    width: 1,
                    fill: Some(rest.chars().next().unwrap().to_ascii_lowercase()),
                });
            }
            let (signed, rest) = if rest.starts_with('s') || rest.starts_with('S') { (true, &rest[1..]) } else { (false, rest) };
            let base = rest.chars().next().ok_or_else(|| err("bad number".into()))?.to_ascii_lowercase();
            let digits = rest[1..].to_ascii_lowercase();
            let size = if size_s.is_empty() {
                None
            } else {
                Some(size_s.parse::<u32>().map_err(|_| err(format!("bad size in {}", text)))?)
            };
            if size == Some(0) {
                return Err(err("zero-width literal".into()));
            }
            let bits_per = match base {
                'b' => 1,
                'o' => 3,
                'h' => 4,
                _ => 0,
            };
            let mut a = BigUint::zero();
            let mut b = BigUint::zero();
            let mut nbits: u32;
            if bits_per == 0 {
                if digits == "x" || digits == "z" || digits == "?" {
                    let w = size.unwrap_or(32);
                    let m = (BigUint::one() << w) - 1u32;
                    if digits == "x" {
                        a = m.clone();
                    }
                    b = m;
                    nbits = w;
                } else {
                    a = BigUint::parse_bytes(digits.as_bytes(), 10).ok_or_else(|| err(format!("bad number {}", text)))?;
                    nbits = std::cmp::max(1, a.bits() as u32);
                }
            } else {
                nbits = 0;
                let m = BigUint::from((1u32 << bits_per) - 1);
                for d in digits.chars() {
                    a <<= bits_per;
                    b <<= bits_per;
                    match d {
                        'x' => {
                            a |= &m;
                            b |= &m;
                        }
                        'z' | '?' => b |= &m,
                        c => {
                            let v = c.to_digit(16).ok_or_else(|| err(format!("bad digit in {}", text)))?;
                            if v >= (1 << bits_per) {
                                return Err(err(format!("bad digit in {}", text)));
                            }
                            a |= BigUint::from(v);
                        }
                    }
                    nbits += bits_per;
                }
            }
            let width = size.unwrap_or(std::cmp::max(32, nbits));
            let nb = std::cmp::max(nbits, 1);
            if width > nb && b.bit((nb - 1) as u64) {
                let ext = ((BigUint::one() << width) - 1u32) ^ ((BigUint::one() << nb) - 1u32);
                b |= &ext;
                if a.bit((nb - 1) as u64) {
                    a |= &ext;
                }
            }
            let m = (BigUint::one() << width) - 1u32;
            Ok(Num { size, signed, a: a & &m, b: b & &m, width, fill: None })
        }
    }
}

pub struct Parser {
    toks: Vec<Token>,
    i: usize,
    /// ports connected by `.name` in the last port connection list
    implicit_conns: Vec<String>,
    typedefs: HashSet<String>,
    /// forward type declarations (`typedef [class] name;`): each needs a definition
    fwd_types: Vec<(String, Loc)>,
    /// types defined by a typedef or a class declaration
    defined_types: HashSet<String>,
    /// names of packages seen so far (for pkg::name)
    packages: HashSet<String>,
    /// names of interfaces seen so far (for interface ports)
    interfaces: HashSet<String>,
    /// type parameter names in the current module
    type_params: HashSet<String>,
    /// type parameters of each class (for `C::T` and out-of-class methods)
    class_tparams: std::collections::HashMap<String, HashSet<String>>,
    /// `timescale changes from the lexer
    pub ts_marks: Vec<(usize, Option<(i32, i32)>)>,
    /// `unconnected_drive changes from the lexer
    pub ud_marks: Vec<(usize, Option<bool>)>,
    /// counter for the names of internal variables and blocks
    uniq: u32,
    /// which value of a min:typ:max expression is used: 0 min, 1 typ, 2 max
    pub mtm: u8,
    /// the first SystemVerilog-only construct read under a 1364 keyword set
    std_error: Option<(usize, ParseError)>,
    /// the class being read, and its members with override specifiers
    cur_class: Option<String>,
    checkers: HashSet<String>,
    overs: Vec<(String, bool, u8, Loc)>,
    /// the forward type after the last `type` keyword of a type parameter
    type_restrict: Option<&'static str>,
    /// lexical scopes being parsed, innermost last: the names declared so
    /// far in each (true for a type). A nearer declaration hides an outer
    /// one of the other kind (IEEE 1800-2017 3.13, 23.9), so an identifier
    /// is a type name only if its nearest declaration is a type.
    scopes: Vec<std::collections::HashMap<String, bool>>,
    /// the names declared in each class body (for the scopes of its
    /// derived classes)
    class_scopes: std::collections::HashMap<String, (Option<String>, std::collections::HashMap<String, bool>)>,
    /// names used as a type of an outer scope, with the depth of the scope
    /// using them: a later declaration of the name in that scope would
    /// change what the earlier use means
    type_uses: Vec<(usize, String)>,
    /// the first such redeclaration
    redecl: Option<ParseError>,
    /// skipping the rest of a broken item (see parser_recover.rs)
    lost: bool,
}

fn binprec(o: &str) -> i32 {
    match o {
        "->" | "<->" => 0,
        "||" => 1,
        "&&" => 2,
        "|" => 3,
        "^" | "~^" | "^~" => 4,
        "&" => 5,
        "==" | "!=" | "===" | "!==" | "==?" | "!=?" => 6,
        "<" | "<=" | ">" | ">=" => 7,
        "<<" | ">>" | "<<<" | ">>>" => 8,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        "**" => 11,
        _ => -1,
    }
}

const UNARY_OPS: &[&str] = &["+", "-", "!", "~", "&", "~&", "|", "~|", "^", "~^", "^~"];
const ASSIGN_OPS: &[(&str, &str)] = &[
    ("+=", "+"),
    ("-=", "-"),
    ("*=", "*"),
    ("/=", "/"),
    ("%=", "%"),
    ("&=", "&"),
    ("|=", "|"),
    ("^=", "^"),
    ("<<=", "<<"),
    (">>=", ">>"),
    ("<<<=", "<<<"),
    (">>>=", ">>>"),
];
const TYPE_KWS: &[&str] = &[
    "logic", "reg", "bit", "int", "integer", "byte", "shortint", "longint", "wire", "tri", "supply0",
    "supply1", "time", "wand", "wor", "uwire", "triand", "trior", "tri0", "tri1", "trireg", "chandle",
];
const NET_KWS: &[&str] = &["wire", "tri", "supply0", "supply1", "wand", "wor", "uwire", "triand", "trior", "tri0", "tri1", "trireg"];
pub const GATES: &[&str] = &[
    "and", "nand", "or", "nor", "xor", "xnor", "buf", "not", "bufif0", "bufif1", "notif0", "notif1", "pullup", "pulldown",
    "tran", "tranif0", "tranif1", "rtran", "rtranif0", "rtranif1", "nmos", "pmos", "rnmos", "rpmos", "cmos", "rcmos",
];
const VAR_TYPE_KWS: &[&str] = &["logic", "reg", "bit", "int", "integer", "byte", "shortint", "longint", "time", "chandle"];

fn tok_text(t: &Tok) -> String {
    match t {
        Tok::Id(s) | Tok::Num(s) | Tok::Str(s) | Tok::Sys(s) | Tok::Time(s) => s.clone(),
        Tok::Kw(s) | Tok::Op(s) => s.to_string(),
        Tok::Eof => "<eof>".into(),
    }
}

impl Parser {
    pub fn new(toks: Vec<Token>) -> Self {
        Parser {
            toks,
            i: 0,
            typedefs: ["mailbox", "semaphore", "process"].iter().map(|s| s.to_string()).collect(),
            packages: ["std".to_string(), "$unit".to_string()].into_iter().collect(),
            interfaces: HashSet::new(),
            type_params: HashSet::new(),
            class_tparams: Default::default(),
            ts_marks: Vec::new(),
            ud_marks: Vec::new(),
            fwd_types: Vec::new(),
            implicit_conns: Vec::new(),
            defined_types: HashSet::new(),
            uniq: 0,
            mtm: 1,
            std_error: None,
            cur_class: None,
            checkers: HashSet::new(),
            overs: Vec::new(),
            type_restrict: None,
            scopes: Vec::new(),
            class_scopes: Default::default(),
            type_uses: Vec::new(),
            redecl: None,
            lost: false,
        }
    }

    /// the tokens, to parse them again
    pub fn into_toks(self) -> Vec<Token> {
        self.toks
    }

    /// at `Name [#(...)] inst [dims] (`: an instance, even when Name is also
    /// a type name (a declaration never has `(` after the declared name)
    fn at_named_type_instance(&self) -> bool {
        let mut k = 1;
        if self.at_k(1, "#") {
            if !self.at_k(2, "(") {
                return false;
            }
            match self.paren_close(2) {
                Some(e) => k = e,
                None => return false,
            }
        }
        if !self.is_id(k) {
            return false;
        }
        k += 1;
        while self.at_k(k, "[") {
            match self.bracket_close(k) {
                Some(e) => k = e,
                None => return false,
            }
        }
        self.at_k(k, "(")
    }

    /// declare `n` in the innermost scope being parsed (`ty`: as a type)
    fn declare(&mut self, n: &str, ty: bool) {
        if let Some(s) = self.scopes.last_mut() {
            s.insert(n.to_string(), ty);
        }
    }

    /// a task or function `n` declared here: it is visible in the whole
    /// scope (it can be called before its declaration, IEEE 1800-2017
    /// 13.4), so an earlier use of `n` as a type of an outer scope would
    /// name the subroutine
    fn declare_sub(&mut self, n: &str) {
        let d = self.scopes.len().wrapping_sub(1);
        if self.redecl.is_none() && self.type_uses.iter().any(|(x, m)| *x == d && m == n) {
            self.redecl = Some(ParseError { loc: self.loc(), msg: format!("{} is used as a type name before the declaration of the subroutine {} in the same scope", n, n) });
        }
        self.declare(n, false);
    }

    /// the type name `n` is used here: note it if it names a type of an
    /// outer scope
    fn type_use(&mut self, n: &str) {
        if let Some(s) = self.scopes.last() {
            if !s.contains_key(n) {
                self.type_uses.push((self.scopes.len() - 1, n.to_string()));
            }
        }
    }

    /// run `f` in a new lexical scope
    fn scoped<T>(&mut self, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        let depth = self.scopes.len();
        self.scopes.push(Default::default());
        let r = f(self);
        self.scopes.truncate(depth);
        self.type_uses.retain(|(d, _)| *d < depth);
        r
    }

    /// the type name at offset k is in fact the identifier being declared:
    /// no identifier follows it after its dimensions (`var T;`,
    /// `wire T [1:0];`, `parameter P = 1`, `input T, ...`)
    fn type_id_is_name(&self, k: usize) -> bool {
        match self.peek(k) {
            Tok::Id(s) if self.is_type_name(s) => {}
            _ => return false,
        }
        if self.at_k(k + 1, "::") || self.at_k(k + 1, "#") {
            return false;
        }
        let mut j = k + 1;
        while self.at_k(j, "[") {
            match self.bracket_close(j) {
                Some(e) => j = e,
                None => return false,
            }
        }
        matches!(self.peek(j), Tok::Op(";" | "," | "=" | ")"))
    }

    /// a data type in a declaration: a type name followed by no identifier
    /// is the declared name instead (implicit type)
    fn opt_decl_dtype(&mut self, default_logic: bool) -> R<Option<DataType>> {
        if self.type_id_is_name(0) {
            let l = self.loc();
            return Ok(default_logic.then(|| DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: l }));
        }
        self.opt_dtype(default_logic)
    }

    /// `type [forward_type]` starting a type parameter declaration: the
    /// restriction is kept for the parameters that follow
    fn accept_type_kw(&mut self) -> bool {
        if !self.accept("type") {
            return false;
        }
        self.type_restrict = None;
        for k in ["enum", "struct", "union", "class"] {
            if self.word_k(0, k) {
                self.i += 1;
                self.type_restrict = Some(k);
                return true;
            }
        }
        if self.word_k(0, "interface") && self.word_k(1, "class") {
            self.i += 2;
            self.type_restrict = Some("interface class");
        }
        true
    }

    /// `e` or `e : typ : max` (a mintypmax_expression): the selected value
    pub(crate) fn mintypmax_tail(&mut self, e: Expr) -> R<Expr> {
        if !self.accept(":") {
            return Ok(e);
        }
        let t = self.expr()?;
        self.expect(":")?;
        let m = self.expr()?;
        Ok(match self.mtm {
            0 => e,
            1 => t,
            _ => m,
        })
    }

    /// a mintypmax_expression
    pub(crate) fn mintypmax(&mut self) -> R<Expr> {
        let e = self.expr()?;
        self.mintypmax_tail(e)
    }

    fn tok(&self) -> &Tok {
        &self.toks[self.i].t
    }
    fn peek(&self, k: usize) -> &Tok {
        &self.toks[std::cmp::min(self.i + k, self.toks.len() - 1)].t
    }
    fn loc(&self) -> Loc {
        let t = &self.toks[self.i];
        Loc { line: t.line, file: t.file }
    }
    fn err<T>(&self, msg: impl Into<String>) -> R<T> {
        Err(ParseError { loc: self.loc(), msg: msg.into() })
    }
    fn at_k(&self, k: usize, s: &str) -> bool {
        match self.peek(k) {
            Tok::Op(x) | Tok::Kw(x) => *x == s,
            _ => false,
        }
    }
    fn at(&self, s: &str) -> bool {
        self.at_k(0, s)
    }
    fn accept(&mut self, s: &str) -> bool {
        if self.at(s) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> R<()> {
        if self.accept(s) {
            Ok(())
        } else {
            self.err(format!("expected '{}', got '{}'", s, tok_text(self.tok())))
        }
    }
    fn adv(&mut self) {
        self.i += 1;
    }
    fn ident(&mut self) -> R<String> {
        match self.tok().clone() {
            Tok::Id(s) => {
                self.adv();
                Ok(s)
            }
            t => self.err(format!("expected identifier, got '{}'", tok_text(&t))),
        }
    }
    /// the token at offset k is an identifier that is never a keyword
    /// (escaped, or not reserved by the active `begin_keywords set)
    pub(crate) fn plain(&self, k: usize) -> bool {
        self.toks[std::cmp::min(self.i + k, self.toks.len() - 1)].plain
    }
    /// the identifier `s` used as a contextual keyword at offset k
    fn id_kw(&self, k: usize, s: &str) -> bool {
        matches!(self.peek(k), Tok::Id(x) if x == s) && !self.plain(k)
    }
    fn is_id(&self, k: usize) -> bool {
        matches!(self.peek(k), Tok::Id(_))
    }
    /// a member / method name after '.': identifiers and keywords used as
    /// array method names
    fn is_member(&self, k: usize) -> bool {
        matches!(self.peek(k), Tok::Id(_) | Tok::Kw("unique" | "and" | "or" | "xor"))
    }
    fn member_name(&mut self) -> R<String> {
        if let Tok::Kw(k @ ("unique" | "and" | "or" | "xor")) = self.tok() {
            let k = k.to_string();
            self.adv();
            return Ok(k);
        }
        self.ident()
    }
    fn id_at(&self, k: usize) -> Option<&str> {
        match self.peek(k) {
            Tok::Id(s) => Some(s.as_str()),
            _ => None,
        }
    }
    fn end_label(&mut self) {
        if self.at(":") && self.is_id(1) {
            self.sv_only("a label after an end keyword");
            self.i += 2;
        }
    }
    fn kw_in(&self, l: &[&str]) -> bool {
        match self.tok() {
            Tok::Kw(s) => l.contains(s),
            _ => false,
        }
    }
    fn is_type_name(&self, s: &str) -> bool {
        for sc in self.scopes.iter().rev() {
            if let Some(t) = sc.get(s) {
                return *t;
            }
        }
        self.typedefs.contains(s) || self.type_params.contains(s)
    }
    /// at `pkg::Type` where pkg is a known package
    fn at_scoped_type(&self, k: usize) -> bool {
        match (self.peek(k), self.peek(k + 2)) {
            (Tok::Id(p), Tok::Id(n)) if p == "std" => self.at_k(k + 1, "::") && matches!(n.as_str(), "mailbox" | "semaphore" | "process"),
            (Tok::Id(p), Tok::Id(n)) => {
                // a name declared in the package or class: its own kind
                if let Some(t) = self.class_scopes.get(p).and_then(|(_, m)| m.get(n)) {
                    return *t && self.at_k(k + 1, "::");
                }
                (self.packages.contains(p) || self.typedefs.contains(p))
                    && (self.typedefs.contains(n) || self.class_tparams.get(p).map_or(false, |t| t.contains(n)))
                    && self.at_k(k + 1, "::")
            }
            _ => false,
        }
    }

    /// end of a balanced `( ... )` starting at token offset k (the `(`)
    fn paren_close(&self, k: usize) -> Option<usize> {
        let mut depth = 0;
        let mut j = k;
        loop {
            match self.peek(j) {
                Tok::Eof => return None,
                Tok::Op("(") => depth += 1,
                Tok::Op(")") => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                _ => {}
            }
            j += 1;
        }
    }

    /// offset just past the `]` matching the `[` at offset k
    fn bracket_close(&self, k: usize) -> Option<usize> {
        let mut depth = 0;
        let mut j = k;
        loop {
            match self.peek(j) {
                Tok::Eof => return None,
                Tok::Op("[") => depth += 1,
                Tok::Op("]") => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j + 1);
                    }
                }
                _ => {}
            }
            j += 1;
        }
    }

    /// end of a scoped name `a [#(..)] :: b [#(..)] :: c` starting at k
    /// (an identifier); None if there is no `::` or `#(` in it
    fn scoped_chain_end(&self, k: usize) -> Option<usize> {
        if !self.is_id(k) {
            return None;
        }
        let mut j = k + 1;
        let mut scoped = false;
        loop {
            if self.at_k(j, "#") && self.at_k(j + 1, "(") {
                j = self.paren_close(j + 1)?;
                scoped = true;
            }
            if self.at_k(j, "::") && self.is_id(j + 1) {
                j += 2;
                scoped = true;
                continue;
            }
            break;
        }
        if scoped { Some(j) } else { None }
    }

    /// a possibly scoped name in an expression: `x`, `p::x`, `C #(..)::x`, `A::B::x`
    fn scoped_name(&mut self) -> R<Expr> {
        let l = self.loc();
        let name = self.ident()?;
        let mut e = mk(ExprKind::Id(name), l);
        loop {
            if self.at("#") && self.at_k(1, "(") && matches!(&e.k, ExprKind::Id(_) | ExprKind::Scoped(..) | ExprKind::TScoped(..)) {
                let args = self.class_param_args()?;
                let kind = match e.k {
                    ExprKind::Id(n) => TypeKind::ClassSpec(None, n, args),
                    ExprKind::Scoped(p, n) => TypeKind::ClassSpec(Some(p), n, args),
                    _ => return self.err("parameterized nested class specializations are not supported"),
                };
                let dt = DataType { kind, signed: None, packed: vec![], loc: l };
                if !self.at("::") {
                    return self.err("expected '::' after a class specialization in an expression");
                }
                e = mk(ExprKind::Type(Box::new(dt)), l);
                continue;
            }
            if self.at("::") && self.is_id(1) {
                self.adv();
                let n = self.ident()?;
                e = match e.k {
                    ExprKind::Id(p) => {
                        // `T::new`, `T::member` of a class type T
                        if self.is_type_name(&p) {
                            self.type_use(&p);
                        }
                        mk(ExprKind::Scoped(p, n), l)
                    }
                    other => mk(ExprKind::TScoped(Box::new(expr_as_type(other, l)), n), l),
                };
                continue;
            }
            return Ok(e);
        }
    }

    // ---------------------------------------------------------------- expressions
    pub fn expr(&mut self) -> R<Expr> {
        let c = self.cond_pred()?;
        if self.at("?") {
            let l = self.loc();
            self.adv();
            let t = self.expr()?;
            self.expect(":")?;
            let f = self.expr()?;
            return Ok(mk(ExprKind::Cond(Box::new(c), Box::new(t), Box::new(f)), l));
        }
        Ok(c)
    }

    /// `expression [matches pattern] { &&& expression [matches pattern] }`
    /// (IEEE 1800-2017 12.6, cond_predicate): a plain expression unless it
    /// has a pattern match or `&&&`
    fn cond_pred(&mut self) -> R<Expr> {
        let l = self.loc();
        let mut items = Vec::new();
        loop {
            let e = self.binary(0)?;
            let p = if self.accept("matches") { Some(self.pattern()?) } else { None };
            items.push((e, p));
            if !self.accept("&&&") {
                break;
            }
        }
        if items.len() == 1 && items[0].1.is_none() {
            return Ok(items.pop().unwrap().0);
        }
        Ok(mk(ExprKind::CondPred(items), l))
    }

    /// a token that ends a pattern (or a pattern-less `tagged member`)
    fn pattern_end(&self, k: usize) -> bool {
        matches!(self.peek(k), Tok::Eof) || [":", "&&&", ")", ",", "}", "?", ";", "]"].iter().any(|t| self.at_k(k, t)) || self.at_k(k, "endcase")
    }

    /// a pattern (IEEE 1800-2017 12.6)
    pub(crate) fn pattern(&mut self) -> R<Pat> {
        let l = self.loc();
        let k = if self.accept(".*") {
            PatKind::Wild
        } else if self.at(".") && self.is_id(1) {
            self.adv();
            PatKind::Var(self.ident()?)
        } else if self.accept("tagged") {
            let m = self.ident()?;
            let sub = if self.pattern_end(0) { None } else { Some(Box::new(self.pattern()?)) };
            PatKind::Tagged(m, sub)
        } else if self.accept("'{") {
            let mut items = Vec::new();
            loop {
                let name = if self.is_id(0) && self.at_k(1, ":") {
                    let n = self.ident()?;
                    self.adv();
                    Some(n)
                } else {
                    None
                };
                items.push((name, self.pattern()?));
                if !self.accept(",") {
                    break;
                }
            }
            self.expect("}")?;
            if items.iter().any(|i| i.0.is_some()) && items.iter().any(|i| i.0.is_none()) {
                return self.err("a structure pattern mixes named and positional members");
            }
            PatKind::Struct(items)
        } else if self.at("(") && self.paren_close(0).is_some_and(|j| self.pattern_end(j)) {
            // ( pattern )
            self.adv();
            let p = self.pattern()?;
            self.expect(")")?;
            return Ok(p);
        } else {
            PatKind::Const(self.binary(0)?)
        };
        Ok(Pat { k, loc: l })
    }

    fn binary(&mut self, minp: i32) -> R<Expr> {
        let mut lhs = self.unary()?;
        loop {
            if self.at_tolerance() {
                break;
            }
            let o = match self.tok() {
                Tok::Op(o) if binprec(o) >= minp && binprec(o) >= 0 => *o,
                Tok::Kw("inside") if minp <= 7 => {
                    let l = self.loc();
                    self.adv();
                    let set = self.inside_set()?;
                    lhs = mk(ExprKind::Inside(Box::new(lhs), set), l);
                    continue;
                }
                _ => break,
            };
            let l = self.loc();
            self.adv();
            // right-assoc for **, left for others
            let rhs = if o == "**" { self.binary(binprec(o))? } else { self.binary(binprec(o) + 1)? };
            lhs = mk(ExprKind::Binop(o, Box::new(lhs), Box::new(rhs)), l);
        }
        Ok(lhs)
    }

    fn inside_set(&mut self) -> R<Vec<Expr>> {
        self.expect("{")?;
        let mut out = Vec::new();
        loop {
            out.push(self.range_or_expr()?);
            if !self.accept(",") {
                break;
            }
        }
        self.expect("}")?;
        Ok(out)
    }

    /// the operator `+/-` or `+%-` of a tolerance range
    fn at_tolerance(&self) -> bool {
        self.at("+") && (self.at_k(1, "/") || self.at_k(1, "%")) && self.at_k(2, "-")
    }

    fn range_or_expr(&mut self) -> R<Expr> {
        if self.at("[") {
            let l = self.loc();
            self.adv();
            let a = self.expr()?;
            if self.at_tolerance() {
                // [a +/- b], [a +%- b]: a tolerance, absolute or in percent
                // of a (IEEE 1800-2023 11.4.13)
                let percent = self.at_k(1, "%");
                self.i += 3;
                let mut b = self.expr()?;
                self.expect("]")?;
                let bin = |o, x: &Expr, y: Expr| mk(ExprKind::Binop(o, Box::new(x.clone()), Box::new(y)), l);
                if percent {
                    b = bin("/", &bin("*", &a, b), mk(ExprKind::Num(parse_number(l, "100")?), l));
                }
                let (mut lo, mut hi) = (bin("-", &a, b.clone()), bin("+", &a, b));
                if percent {
                    // (a percentage of a negative value has the bounds swapped)
                    let neg = bin("<", &a, mk(ExprKind::Num(parse_number(l, "0")?), l));
                    let pick = |x: &Expr, y: &Expr| mk(ExprKind::Cond(Box::new(neg.clone()), Box::new(x.clone()), Box::new(y.clone())), l);
                    (lo, hi) = (pick(&hi, &lo), pick(&lo, &hi));
                }
                return Ok(mk(ExprKind::ValRange(Box::new(lo), Box::new(hi)), l));
            }
            self.expect(":")?;
            let b = self.expr()?;
            self.expect("]")?;
            Ok(mk(ExprKind::ValRange(Box::new(a), Box::new(b)), l))
        } else {
            self.expr()
        }
    }

    fn unary(&mut self) -> R<Expr> {
        if let Tok::Op(o) = self.tok() {
            if UNARY_OPS.contains(o) {
                let o = *o;
                let l = self.loc();
                self.adv();
                let a = self.unary()?;
                return Ok(mk(ExprKind::Unop(o, Box::new(a)), l));
            }
            if *o == "++" || *o == "--" {
                let o = *o;
                let l = self.loc();
                self.adv();
                let a = self.unary()?;
                return Ok(mk(ExprKind::IncDec(Box::new(a), o, true), l));
            }
        }
        self.primary()
    }

    fn call_args(&mut self) -> R<Vec<Option<Expr>>> {
        // `super.new(default)`
        if self.at("default") && self.i >= 4 && matches!(&self.toks[self.i - 2].t, Tok::Kw("new")) || matches!(&self.toks[self.i.saturating_sub(2)].t, Tok::Id(n) if n == "new") && self.at("default") {
            return self.ctor_args();
        }
        let mut args = Vec::new();
        if !self.at(")") {
            loop {
                // positional arguments precede named ones (IEEE 1800-2017 13.5.4)
                let named_before = matches!(args.last(), Some(Some(Expr { k: ExprKind::NamedArg(..), .. })));
                if named_before && !(self.at(".") && self.is_id(1)) {
                    return self.err("a positional (or empty) argument follows a named argument");
                }
                if self.at(",") || self.at(")") {
                    args.push(None);
                } else if self.at(".") && self.is_id(1) {
                    // named argument binding
                    let l = self.loc();
                    self.adv();
                    let n = self.ident()?;
                    self.expect("(")?;
                    let e = if self.at(")") { None } else { Some(Box::new(self.expr()?)) };
                    self.expect(")")?;
                    args.push(Some(mk(ExprKind::NamedArg(n, e), l)));
                } else {
                    args.push(Some(self.expr()?));
                }
                if !self.accept(",") {
                    break;
                }
            }
        }
        self.expect(")")?;
        Ok(args)
    }

    /// `virtual [interface] name` starting a virtual interface type
    fn at_virtual_if(&self) -> bool {
        self.word_k(0, "virtual")
            && (self.word_k(1, "interface") || matches!(self.peek(1), Tok::Id(_)))
            && !["class", "function", "task", "protected", "local", "static", "extern", "pure", "automatic"].iter().any(|w| self.word_k(1, w))
    }

    fn at_type_start(&self) -> bool {
        if self.at_virtual_if() {
            return true;
        }
        match self.tok() {
            Tok::Kw(k) => TYPE_KWS.contains(k) || matches!(*k, "string" | "struct" | "union" | "enum" | "real" | "realtime" | "shortreal" | "chandle"),
            Tok::Id(s) => self.is_type_name(s) && !self.at_k(1, "(") && !self.at_k(1, "::") || self.at_scoped_type(0),
            _ => false,
        }
    }

    fn primary(&mut self) -> R<Expr> {
        let l = self.loc();
        let t = self.tok().clone();
        let e = match t {
            Tok::Num(s) => {
                self.adv();
                if s.contains('.') || ((s.contains('e') || s.contains('E')) && !s.contains('\'')) {
                    mk(ExprKind::Real(s.replace('_', "").parse::<f64>().map_err(|_| ParseError { loc: l, msg: "bad real".into() })?), l)
                } else {
                    mk(ExprKind::Num(parse_number(l, &s)?), l)
                }
            }
            Tok::Time(s) => {
                self.adv();
                let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap();
                let v: f64 = s[..split].parse().map_err(|_| ParseError { loc: l, msg: "bad time".into() })?;
                let exp = match &s[split..] {
                    "s" => 0,
                    "ms" => -3,
                    "us" => -6,
                    "ns" => -9,
                    "ps" => -12,
                    _ => -15,
                };
                mk(ExprKind::Time(v, exp), l)
            }
            Tok::Str(s) => {
                self.adv();
                mk(ExprKind::Str(s), l)
            }
            Tok::Kw("tagged") => {
                // tagged union expression `tagged member [primary]` (11.9)
                self.adv();
                let m = self.ident()?;
                let starts = match self.tok() {
                    Tok::Num(_) | Tok::Id(_) | Tok::Str(_) | Tok::Sys(_) | Tok::Time(_) | Tok::Kw("tagged" | "this" | "super" | "null") => true,
                    // (a void member's `tagged m` is never an operand of a binary operator)
                    Tok::Op(o) => matches!(*o, "(" | "'{" | "{") || UNARY_OPS.contains(o),
                    _ => false,
                };
                let v = if starts { Some(Box::new(self.unary()?)) } else { None };
                return Ok(mk(ExprKind::Tagged(m, v), l));
            }
            Tok::Sys(s) => {
                self.adv();
                let args = if self.accept("(") {
                    let mut args = Vec::new();
                    if !self.at(")") {
                        loop {
                            if self.at(",") || self.at(")") {
                                args.push(None);
                            } else if self.at("@") {
                                // clocking event argument of a sampled-value function
                                args.push(Some(self.sva_event_arg()?));
                            } else if self.at_type_start() && !self.is_value_id() {
                                let start = self.i;
                                let dt = self.data_type()?;
                                if self.at("'") || self.at("'{") || self.at("::") {
                                    // a cast T'(e) or N'(e), a typed pattern or
                                    // a class scope C#(...)::m: an expression
                                    self.i = start;
                                    args.push(Some(self.expr()?));
                                } else {
                                    args.push(Some(mk(ExprKind::Type(Box::new(dt)), l)));
                                }
                            } else {
                                args.push(Some(self.expr()?));
                            }
                            if !self.accept(",") {
                                break;
                            }
                        }
                    }
                    self.expect(")")?;
                    args
                } else {
                    Vec::new()
                };
                mk(ExprKind::SysCall(s, args), l)
            }
            Tok::Op("(") => {
                self.adv();
                let e = self.expr()?;
                // an assignment in parentheses is an expression (11.3.6)
                if self.at("=") {
                    self.adv();
                    let r = self.expr()?;
                    self.expect(")")?;
                    return self.postfix(mk(ExprKind::AssignX(Box::new(e), Box::new(r)), l));
                }
                if let Some((_, op)) = ASSIGN_OPS.iter().find(|(a, _)| self.at(a)) {
                    self.adv();
                    let r = self.expr()?;
                    self.expect(")")?;
                    let v = mk(ExprKind::Binop(op, Box::new(e.clone()), Box::new(r)), l);
                    return self.postfix(mk(ExprKind::AssignX(Box::new(e), Box::new(v)), l));
                }
                // ( min : typ : max )
                let e = self.mintypmax_tail(e)?;
                self.expect(")")?;
                // a size cast with a parenthesized width: (N+1)'(e) (6.24.1,
                // casting_type ::= constant_primary)
                if self.at("'") && self.at_k(1, "(") {
                    self.i += 2;
                    let x = self.expr()?;
                    self.expect(")")?;
                    return self.postfix(mk(ExprKind::Cast(Box::new(Cast::Width(e)), Box::new(x)), l));
                }
                return self.postfix(e);
            }
            Tok::Op("'{") => {
                self.adv();
                let items = self.pattern_items()?;
                mk(ExprKind::Pattern(items), l)
            }
            Tok::Op("$") => {
                self.adv();
                mk(ExprKind::Dollar, l)
            }
            Tok::Id(ref n) if n == "new" && !self.plain(0) && !self.at_k(1, "[") => {
                self.adv();
                if self.accept("(") {
                    let args = self.call_args()?;
                    return Ok(mk(ExprKind::ClassNew(args), l));
                }
                if self.is_id(0) {
                    let src = self.expr()?;
                    return Ok(mk(ExprKind::NewCopy(Box::new(src)), l));
                }
                return Ok(mk(ExprKind::ClassNew(vec![]), l));
            }
            Tok::Id(ref n) if n == "new" && !self.plain(0) && self.at_k(1, "[") => {
                self.i += 2;
                let size = self.expr()?;
                self.expect("]")?;
                let src = if self.accept("(") {
                    let e = self.expr()?;
                    self.expect(")")?;
                    Some(Box::new(e))
                } else {
                    None
                };
                return Ok(mk(ExprKind::New(Box::new(size), src), l));
            }
            Tok::Op("{") if self.at_k(1, "<<") || self.at_k(1, ">>") => {
                let left = self.at_k(1, "<<");
                self.i += 2;
                let slice = if self.at("{") {
                    None
                } else if self.at_type_start() && !self.is_value_id() {
                    let dt = self.data_type()?;
                    Some(Box::new(mk(ExprKind::Type(Box::new(dt)), l)))
                } else {
                    // slice_size: a constant expression (IEEE 1800-2017 11.4.14)
                    Some(Box::new(self.expr()?))
                };
                self.expect("{")?;
                let mut items = vec![self.stream_item()?];
                while self.accept(",") {
                    items.push(self.stream_item()?);
                }
                self.expect("}")?;
                self.expect("}")?;
                mk(ExprKind::Stream(left, slice, items), l)
            }
            Tok::Op("{") => {
                self.adv();
                if self.accept("}") {
                    return Ok(mk(ExprKind::Concat(vec![]), l));
                }
                let first = self.expr()?;
                if self.at("{") {
                    self.adv();
                    let mut items = vec![self.expr()?];
                    while self.accept(",") {
                        items.push(self.expr()?);
                    }
                    self.expect("}")?;
                    self.expect("}")?;
                    mk(ExprKind::Repl(Box::new(first), items), l)
                } else {
                    let mut items = vec![first];
                    while self.accept(",") {
                        items.push(self.expr()?);
                    }
                    self.expect("}")?;
                    mk(ExprKind::Concat(items), l)
                }
            }
            Tok::Kw(k @ ("signed" | "unsigned")) if self.at_k(1, "'") => {
                self.i += 2;
                self.expect("(")?;
                let e = self.expr()?;
                self.expect(")")?;
                let c = if k == "signed" { Cast::Signed } else { Cast::Unsigned };
                mk(ExprKind::Cast(Box::new(c), Box::new(e)), l)
            }
            Tok::Kw(k) if (TYPE_KWS.contains(&k) || matches!(k, "string" | "real" | "realtime" | "shortreal")) && self.at_k(1, "'") => {
                let dt = self.data_type()?;
                self.expect("'")?;
                self.expect("(")?;
                let e = self.expr()?;
                self.expect(")")?;
                mk(ExprKind::Cast(Box::new(Cast::Type(dt)), Box::new(e)), l)
            }
            Tok::Kw("null") => {
                self.adv();
                mk(ExprKind::Null, l)
            }
            Tok::Kw("type") if self.at_k(1, "(") => {
                // a type reference (6.23) in an expression: compared with
                // another one, or the type of a cast `type(e)'(x)`
                let dt = self.data_type()?;
                if self.at("'") && self.at_k(1, "(") {
                    self.i += 2;
                    let e = self.expr()?;
                    self.expect(")")?;
                    return Ok(mk(ExprKind::Cast(Box::new(Cast::Type(dt)), Box::new(e)), l));
                }
                mk(ExprKind::Type(Box::new(dt)), l)
            }
            Tok::Id(_) => {
                let base = self.scoped_name()?;
                if self.at("'") && self.at_k(1, "(") && matches!(base.k, ExprKind::Id(_) | ExprKind::Scoped(..)) {
                    self.i += 2;
                    let e = self.expr()?;
                    self.expect(")")?;
                    let dt = match base.k {
                        ExprKind::Id(n) => DataType { kind: TypeKind::Named(None, n), signed: None, packed: vec![], loc: l },
                        ExprKind::Scoped(p, n) => DataType { kind: TypeKind::Named(Some(p), n), signed: None, packed: vec![], loc: l },
                        _ => unreachable!(),
                    };
                    return Ok(mk(ExprKind::Cast(Box::new(Cast::Type(dt)), Box::new(e)), l));
                }
                if (self.at("'") && self.at_k(1, "{") || self.at("'{")) && matches!(base.k, ExprKind::Id(_) | ExprKind::Scoped(..)) {
                    // typed assignment pattern Type'{...} (IEEE 1800-2017 10.9):
                    // the pattern takes the type
                    self.i += if self.at("'{") { 1 } else { 2 };
                    let items = self.pattern_items()?;
                    let dt = match base.k {
                        ExprKind::Id(n) => DataType { kind: TypeKind::Named(None, n), signed: None, packed: vec![], loc: l },
                        ExprKind::Scoped(p, n) => DataType { kind: TypeKind::Named(Some(p), n), signed: None, packed: vec![], loc: l },
                        _ => unreachable!(),
                    };
                    let pat = mk(ExprKind::Pattern(items), l);
                    return self.postfix(mk(ExprKind::Cast(Box::new(Cast::Type(dt)), Box::new(pat)), l));
                }
                base
            }
            Tok::Kw(_) | Tok::Op(_) | Tok::Eof => {
                // sized cast: number'(expr) handled here when number is followed by '
                return self.err(format!("unexpected '{}' in expression", tok_text(&t)));
            }
        };
        // width cast N'(e)
        if self.at("'") && self.at_k(1, "(") {
            self.i += 2;
            let x = self.expr()?;
            self.expect(")")?;
            return Ok(mk(ExprKind::Cast(Box::new(Cast::Width(e)), Box::new(x)), l));
        }
        self.postfix(e)
    }

    /// an identifier that names a value rather than a type
    fn is_value_id(&self) -> bool {
        match self.tok() {
            Tok::Id(s) => !self.is_type_name(s) && !self.at_scoped_type(0),
            _ => false,
        }
    }

    fn pattern_items(&mut self) -> R<Vec<PatItem>> {
        let mut items = Vec::new();
        if self.accept("}") {
            return Ok(items);
        }
        loop {
            if self.accept("default") {
                self.expect(":")?;
                items.push(PatItem::Default(self.expr()?));
            } else if self.is_id(0) && self.at_k(1, ":") {
                let n = self.ident()?;
                self.adv();
                items.push(PatItem::Named(n, self.expr()?));
            } else if matches!(self.tok(), Tok::Kw(k) if matches!(*k, "int" | "integer" | "logic" | "bit" | "reg" | "byte" | "shortint" | "longint" | "real" | "shortreal" | "realtime" | "time" | "string")) {
                // a type key `int: value` (IEEE 1800 10.9.1)
                let l = self.loc();
                let dt = self.data_type()?;
                self.expect(":")?;
                items.push(PatItem::Keyed(mk(ExprKind::Type(Box::new(dt)), l), self.expr()?));
            } else {
                let e = self.expr()?;
                if self.at("{") {
                    // replication inside pattern: '{n{x}}
                    self.adv();
                    let mut inner = vec![self.expr()?];
                    while self.accept(",") {
                        inner.push(self.expr()?);
                    }
                    self.expect("}")?;
                    let l = e.loc;
                    items.push(PatItem::Pos(mk(ExprKind::Repl(Box::new(e), inner), l)));
                } else if self.at(":") {
                    // index key: treat numeric keys positionally by value later
                    self.adv();
                    let v = self.expr()?;
                    match &e.k {
                        ExprKind::Id(n) => items.push(PatItem::Named(n.clone(), v)),
                        _ => items.push(PatItem::Keyed(e, v)),
                    }
                } else {
                    items.push(PatItem::Pos(e));
                }
            }
            if !self.accept(",") {
                break;
            }
        }
        self.expect("}")?;
        Ok(items)
    }

    /// `with (expr)` after an array method call
    fn with_clause(&mut self, e: Expr) -> R<Expr> {
        if is_randomize_call(&e) {
            return self.rand_with(e);
        }
        if self.id_kw(0, "with") && self.at_k(1, "(") {
            let l = self.loc();
            self.i += 2;
            let w = self.expr()?;
            self.expect(")")?;
            let call = match e.k {
                ExprKind::Member(b, m) => mk(ExprKind::MethodCall(b, m, vec![]), e.loc),
                _ => e,
            };
            return Ok(mk(ExprKind::With(Box::new(call), Box::new(w)), l));
        }
        Ok(e)
    }

    fn postfix(&mut self, mut e: Expr) -> R<Expr> {
        loop {
            let l = self.loc();
            if let Tok::Op(o @ ("++" | "--")) = self.tok() {
                let o = *o;
                self.adv();
                e = mk(ExprKind::IncDec(Box::new(e), o, false), l);
                continue;
            }
            if self.id_kw(0, "with") && self.at_k(1, "(") && matches!(e.k, ExprKind::MethodCall(..) | ExprKind::Member(..)) {
                e = self.with_clause(e)?;
                continue;
            }
            if self.at("[") {
                self.adv();
                let a = self.expr()?;
                e = if self.accept(":") {
                    let b = self.expr()?;
                    self.expect("]")?;
                    mk(ExprKind::Range(Box::new(e), Box::new(a), Box::new(b)), l)
                } else if self.at("+:") || self.at("-:") {
                    let plus = self.at("+:");
                    self.adv();
                    let w = self.expr()?;
                    self.expect("]")?;
                    mk(ExprKind::IdxRange(Box::new(e), Box::new(a), Box::new(w), plus), l)
                } else {
                    self.expect("]")?;
                    mk(ExprKind::Index(Box::new(e), Box::new(a)), l)
                };
            } else if self.at(".") && self.is_member(1) {
                self.adv();
                let n = self.member_name()?;
                if self.at("(") {
                    self.adv();
                    let args = self.call_args()?;
                    let args = method_args(args, l);
                    e = mk(ExprKind::MethodCall(Box::new(e), n, args), l);
                    e = self.rand_with(e)?;
                } else if n == "randomize" {
                    e = mk(ExprKind::MethodCall(Box::new(e), n, vec![]), l);
                    e = self.rand_with(e)?;
                } else if n == "super" && matches!(&e.k, ExprKind::Id(t) if t == "this") {
                    // `this.super` is `super` (IEEE 1800-2017 8.15)
                    e = mk(ExprKind::Id(n), l);
                } else {
                    e = mk(ExprKind::Member(Box::new(e), n), l);
                }
            } else if self.at("(") && matches!(e.k, ExprKind::Id(_) | ExprKind::Scoped(..) | ExprKind::TScoped(..) | ExprKind::Member(..)) {
                self.adv();
                let args = self.call_args()?;
                e = mk(ExprKind::Call(Box::new(e), args), l);
                e = self.rand_with(e)?;
            } else if matches!(&e.k, ExprKind::Id(n) if n == "randomize") && self.word_k(0, "with") {
                e = mk(ExprKind::Call(Box::new(e), vec![]), l);
                e = self.rand_with(e)?;
            } else {
                return Ok(e);
            }
        }
    }

    fn range_(&mut self) -> R<(Expr, Option<Expr>)> {
        self.expect("[")?;
        let msb = self.expr()?;
        let lsb = if self.accept(":") { Some(self.expr()?) } else { None };
        self.expect("]")?;
        Ok((msb, lsb))
    }

    // ---------------------------------------------------------------- types
    fn packed_dims(&mut self) -> R<Vec<(Expr, Expr)>> {
        let mut ds = Vec::new();
        while self.at("[") {
            if self.at_k(1, "]") {
                // an open packed dimension (DPI formals: `bit []`)
                let l = self.loc();
                self.adv();
                self.adv();
                let open = mk(ExprKind::Id("$open".into()), l);
                ds.push((open.clone(), open));
                continue;
            }
            match self.range_()? {
                (m, Some(ls)) => ds.push((m, ls)),
                (_, None) => return self.err("packed dimension needs [msb:lsb]"),
            }
        }
        Ok(ds)
    }

    /// an item of a streaming concatenation: `expression [with
    /// [array_range_expression]]` (11.4.14.4); the range is kept as a
    /// `With` of the item and the slice `item[a:b]` (`item[i]` for a single
    /// index)
    fn stream_item(&mut self) -> R<Expr> {
        let e = self.expr()?;
        if !((self.at("with") || self.id_kw(0, "with")) && self.at_k(1, "[")) {
            return Ok(e);
        }
        let l = self.loc();
        self.i += 2;
        let a = self.expr()?;
        let b = Box::new(e.clone());
        let r = if self.accept(":") {
            let hi = self.expr()?;
            mk(ExprKind::Range(b, Box::new(a), Box::new(hi)), l)
        } else if self.at("+:") || self.at("-:") {
            let up = self.at("+:");
            self.adv();
            let w = self.expr()?;
            mk(ExprKind::IdxRange(b, Box::new(a), Box::new(w), up), l)
        } else {
            mk(ExprKind::Range(b, Box::new(a.clone()), Box::new(a)), l)
        };
        self.expect("]")?;
        Ok(mk(ExprKind::With(Box::new(e), Box::new(r)), l))
    }

    /// an integral number in an enum member range (6.19.2)
    fn enum_range_number(&mut self) -> R<i64> {
        let l = self.loc();
        if let Tok::Num(s) = self.tok().clone() {
            if !s.contains('.') {
                let n = parse_number(l, &s)?;
                if n.b.is_zero() {
                    if let Some(v) = num_traits::ToPrimitive::to_i64(&n.a) {
                        self.adv();
                        return Ok(v);
                    }
                }
            }
        }
        self.err(format!("expected an integral number in an enum member range, got '{}'", tok_text(self.tok())))
    }

    fn data_type(&mut self) -> R<DataType> {
        match self.opt_dtype(false)? {
            Some(d) => Ok(d),
            None => self.err(format!("expected a type, got '{}'", tok_text(self.tok()))),
        }
    }

    pub fn opt_dtype(&mut self, default_logic: bool) -> R<Option<DataType>> {
        let l = self.loc();
        let mkdt = |kind, signed, packed| DataType { kind, signed, packed, loc: l };
        if self.at_virtual_if() {
            self.adv();
            if self.word_k(0, "interface") {
                self.adv();
            }
            let name = self.ident()?;
            // interface parameters do not change the type here
            if self.at("#") {
                self.adv();
                self.expect("(")?;
                let mut depth = 1;
                while depth > 0 {
                    match self.tok() {
                        Tok::Eof => return self.err("unterminated interface parameters"),
                        Tok::Op("(") => depth += 1,
                        Tok::Op(")") => depth -= 1,
                        _ => {}
                    }
                    self.adv();
                }
            }
            // a modport restricts access only
            if self.at(".") {
                self.adv();
                self.ident()?;
            }
            return Ok(Some(mkdt(TypeKind::VirtualIf(name), None, vec![])));
        }
        match self.tok().clone() {
            Tok::Kw("enum") => {
                self.adv();
                let ebase = if self.at("{") { None } else { Some(Box::new(self.data_type()?)) };
                self.expect("{")?;
                let mut members = Vec::new();
                loop {
                    let n = self.ident()?;
                    // `name[N]` declares name0 .. name(N-1), `name[N:M]`
                    // declares nameN .. nameM (6.19.2); the value applies
                    // to the first name, the others count up from it
                    let mut names = vec![];
                    if self.accept("[") {
                        let a = self.enum_range_number()?;
                        let (lo, hi) = if self.accept(":") {
                            (a, self.enum_range_number()?)
                        } else {
                            if a == 0 {
                                return self.err(format!("enum member range '{}[0]' declares no names", n));
                            }
                            (0, a - 1)
                        };
                        self.expect("]")?;
                        let step: i64 = if hi >= lo { 1 } else { -1 };
                        let mut k = lo;
                        loop {
                            names.push(format!("{}{}", n, k));
                            if k == hi {
                                break;
                            }
                            k += step;
                        }
                    } else {
                        names.push(n);
                    }
                    let v = if self.accept("=") { Some(self.expr()?) } else { None };
                    let mut v = v;
                    for n in names {
                        self.declare(&n, false);
                        members.push((n, v.take()));
                    }
                    if !self.accept(",") {
                        break;
                    }
                }
                self.expect("}")?;
                let packed = self.packed_dims()?;
                Ok(Some(mkdt(TypeKind::Enum(ebase, members), None, packed)))
            }
            Tok::Kw(k @ ("struct" | "union")) => {
                self.adv();
                // union [tagged] [packed [signing]] (`packed tagged` is accepted too)
                let mut tagged = k == "union" && self.accept("tagged");
                // `union soft [packed]` (IEEE 1800-2023 7.3.1): a packed union
                // whose members may differ in width (each is right-justified;
                // Talos packed unions already align members at bit 0)
                let soft = k == "union" && !tagged && self.word_k(0, "soft");
                if soft {
                    self.adv();
                }
                let packed = self.accept("packed") || soft;
                if k == "union" && !tagged {
                    tagged = self.accept("tagged");
                }
                let signed = if self.accept("signed") {
                    Some(true)
                } else if self.accept("unsigned") {
                    Some(false)
                } else {
                    None
                };
                self.expect("{")?;
                let mut fields = Vec::new();
                while !self.accept("}") {
                    // random qualifier of a member (18.4)
                    if self.word_k(0, "rand") || self.word_k(0, "randc") {
                        self.adv();
                    }
                    let dt = if tagged && self.at("void") {
                        // a void member of a tagged union (7.3.2)
                        let vl = self.loc();
                        self.adv();
                        DataType { kind: TypeKind::Base("void"), signed: None, packed: vec![], loc: vl }
                    } else {
                        self.data_type()?
                    };
                    loop {
                        let n = self.ident()?;
                        let ud = self.udims()?;
                        // a default member value (7.2.2)
                        let init = if self.accept("=") { Some(self.expr()?) } else { None };
                        fields.push(StructField { dt: dt.clone(), name: n, udims: ud, init });
                        if !self.accept(",") {
                            break;
                        }
                    }
                    self.expect(";")?;
                }
                let pd = self.packed_dims()?;
                Ok(Some(mkdt(TypeKind::Struct { packed, union: k == "union", tagged, fields }, signed, pd)))
            }
            Tok::Kw("string") => {
                self.adv();
                Ok(Some(mkdt(TypeKind::String, None, vec![])))
            }
            Tok::Kw(k @ ("real" | "realtime" | "shortreal")) => {
                self.adv();
                // shortreal is a built-in named type (it is a real in expressions;
                // DPI passes it as a C float)
                Ok(Some(mkdt(if k != "real" { TypeKind::Named(None, k.into()) } else { TypeKind::Real }, None, vec![])))
            }
            Tok::Kw("event") => {
                self.adv();
                Ok(Some(mkdt(TypeKind::Event, None, vec![])))
            }
            Tok::Kw("type") if self.at_k(1, "(") => {
                // type reference (6.23): type(data_type) or type(expression)
                self.i += 2;
                let il = self.loc();
                if let (true, true, Some(c)) = (self.word_k(0, "this"), self.at_k(1, ")"), self.cur_class.clone()) {
                    // the enclosing class (IEEE 1800-2023 6.23)
                    self.i += 2;
                    return Ok(Some(mkdt(TypeKind::Named(None, c), None, vec![])));
                }
                let inner = if self.at_type_start() && !self.is_value_id() {
                    let dt = self.data_type()?;
                    mk(ExprKind::Type(Box::new(dt)), il)
                } else {
                    self.expr()?
                };
                self.expect(")")?;
                Ok(Some(mkdt(TypeKind::TypeOf(Box::new(inner)), None, vec![])))
            }
            Tok::Id(s) if self.is_type_name(&s) && self.at_k(1, "#") => {
                self.adv();
                let args = self.class_param_args()?;
                let dt = mkdt(TypeKind::ClassSpec(None, s, args), None, vec![]);
                Ok(Some(self.type_chain(dt)?))
            }
            Tok::Id(s) if self.is_type_name(&s) && !self.at_scoped_type(0) => {
                self.adv();
                self.type_use(&s);
                let signed = if self.accept("signed") { Some(true) } else if self.accept("unsigned") { Some(false) } else { None };
                let pd = self.packed_dims()?;
                Ok(Some(mkdt(TypeKind::Named(None, s), signed, pd)))
            }
            Tok::Id(p) if self.at_scoped_type(0) => {
                self.i += 2;
                let mut p = p;
                let mut n = self.ident()?;
                // nested class types: Outer::Inner::Deep (scope "Outer::Inner")
                while self.at("::") && matches!(self.peek(1), Tok::Id(x) if self.typedefs.contains(x)) {
                    self.adv();
                    p = format!("{}::{}", p, n);
                    n = self.ident()?;
                }
                if self.at("#") {
                    let args = self.class_param_args()?;
                    let dt = mkdt(TypeKind::ClassSpec(Some(p), n, args), None, vec![]);
                    return Ok(Some(self.type_chain(dt)?));
                }
                if self.at("::") && self.id_at(1).map_or(false, |x| self.typedefs.contains(x)) {
                    let dt = mkdt(TypeKind::Named(Some(p), n), None, vec![]);
                    return Ok(Some(self.type_chain(dt)?));
                }
                let pd = self.packed_dims()?;
                Ok(Some(mkdt(TypeKind::Named(Some(p), n), None, pd)))
            }
            _ => {
                let base = match self.tok() {
                    Tok::Kw(s) if TYPE_KWS.contains(s) => {
                        let s = *s;
                        self.adv();
                        Some(s)
                    }
                    _ => None,
                };
                let signed = match self.tok() {
                    Tok::Kw("signed") => {
                        self.adv();
                        Some(true)
                    }
                    Tok::Kw("unsigned") => {
                        self.adv();
                        Some(false)
                    }
                    _ => None,
                };
                let packed = self.packed_dims()?;
                if base.is_none() && signed.is_none() && packed.is_empty() {
                    if default_logic {
                        Ok(Some(mkdt(TypeKind::Implicit, None, vec![])))
                    } else {
                        Ok(None)
                    }
                } else {
                    Ok(Some(mkdt(base.map(TypeKind::Base).unwrap_or(TypeKind::Implicit), signed, packed)))
                }
            }
        }
    }

    /// `::T` suffixes of a class type naming nested types
    fn type_chain(&mut self, mut dt: DataType) -> R<DataType> {
        while self.at("::") && self.id_at(1).map_or(false, |x| self.typedefs.contains(x)) {
            self.adv();
            let n = self.ident()?;
            let l = dt.loc;
            dt = DataType { kind: TypeKind::Scoped(Box::new(dt), n), signed: None, packed: vec![], loc: l };
        }
        dt.packed = self.packed_dims()?;
        Ok(dt)
    }

    fn udims(&mut self) -> R<Vec<UDim>> {
        let mut ds = Vec::new();
        while self.at("[") {
            if self.at_k(1, "]") {
                self.i += 2;
                ds.push(UDim::Dyn);
                continue;
            }
            if self.at_k(1, "$") {
                self.i += 2;
                let bound = if self.accept(":") { Some(self.expr()?) } else { None };
                self.expect("]")?;
                ds.push(UDim::Queue(bound));
                continue;
            }
            if self.at_k(1, "*") && self.at_k(2, "]") {
                self.i += 3;
                ds.push(UDim::Assoc(None));
                continue;
            }
            {
                let save = self.i;
                self.adv();
                let is_type = match self.tok() {
                    Tok::Kw(k) => TYPE_KWS.contains(k) || matches!(*k, "string" | "struct" | "union" | "enum"),
                    Tok::Id(s) => (self.is_type_name(s) || self.at_scoped_type(0)) && !self.at_k(1, ":") || self.at_scoped_type(0),
                    _ => false,
                };
                if is_type {
                    let dt = self.data_type()?;
                    self.expect("]")?;
                    ds.push(UDim::Assoc(Some(dt)));
                    continue;
                }
                self.i = save;
            }
            let d = self.range_()?;
            // IEEE 1800-2017 7.4.2: a dimension is a constant integral
            // expression (`null` is not one, nor a queue `$`)
            if matches!(d.0.k, ExprKind::Null) || matches!(d.1.as_ref().map(|b| &b.k), Some(ExprKind::Null)) {
                return self.err("`null` cannot be an array dimension");
            }
            match d {
                (a, Some(b)) => ds.push(UDim::Range(a, b)),
                (a, None) => {
                    self.i -= 1;
                    self.sv_only("an unpacked dimension given by its size");
                    self.i += 1;
                    ds.push(UDim::Size(a))
                }
            }
        }
        Ok(ds)
    }

    fn typedef(&mut self) -> R<Item> {
        self.expect("typedef")?;
        let iface_class = self.word_k(0, "interface") && self.word_k(1, "class");
        if (self.word_k(0, "class") && self.is_id(1) && self.at_k(2, ";")) || (iface_class && self.is_id(2) && self.at_k(3, ";")) {
            self.i += if iface_class { 2 } else { 1 };
            let n = self.ident()?;
            self.expect(";")?;
            self.fwd_types.push((n.clone(), self.loc()));
            self.declare(&n, true);
            self.typedefs.insert(n);
            return Ok(Item::Ignored("forward class typedef", self.loc()));
        }
        // forward typedef: typedef [enum|struct|union] name;
        if (self.is_id(0) && self.at_k(1, ";")) || ((self.at("enum") || self.at("struct") || self.at("union")) && self.is_id(1) && self.at_k(2, ";")) {
            if !self.is_id(0) {
                self.adv();
            }
            let n = self.ident()?;
            self.expect(";")?;
            self.fwd_types.push((n.clone(), self.loc()));
            self.declare(&n, true);
            self.typedefs.insert(n);
            return Ok(Item::Ignored("forward typedef", self.loc()));
        }
        let dt = self.data_type()?;
        let name = self.ident()?;
        let ud = self.udims()?;
        self.expect(";")?;
        self.defined_types.insert(name.clone());
        self.declare(&name, true);
        self.typedefs.insert(name.clone());
        Ok(Item::Typedef(name, dt, ud))
    }

    /// a typedef among the declarations of a function or block
    fn local_typedef(&mut self) -> R<Option<Decl>> {
        let l = self.loc();
        Ok(match self.typedef()? {
            Item::Typedef(name, dt, udims) => Some(Decl { kind: DKind::Typedef, dt, name, udims, init: None, loc: l, is_const: false, automatic: false, is_static: false, drive: Default::default() }),
            _ => None,
        })
    }

    /// parameter / localparam declarations among the declarations of a
    /// block or function (block_item_declaration): local constants
    fn local_params(&mut self) -> R<Vec<Decl>> {
        let l = self.loc();
        self.adv();
        if self.at("type") {
            return self.err("type parameters in blocks are not supported");
        }
        let dt = self.opt_decl_dtype(false)?;
        let mut out = Vec::new();
        loop {
            let p = self.param_assign(dt.clone(), true, false)?;
            let Some(v) = p.val else {
                return self.err(format!("parameter {} needs a value", p.name));
            };
            let dt = p.dt.unwrap_or(DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: l });
            out.push(Decl { kind: DKind::Param, dt, name: p.name, udims: p.udims, init: Some(v), loc: p.loc, is_const: true, automatic: false, is_static: false, drive: Default::default() });
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(out)
    }

    /// `let name [(ports)] = expression;` (11.12)
    fn let_decl(&mut self) -> R<LetDecl> {
        let l = self.loc();
        self.adv();
        let name = self.ident()?;
        let mut ports = Vec::new();
        if self.accept("(") {
            while !self.at(")") {
                // untyped formals: a name alone; otherwise a type (or
                // `untyped`) before the name
                let dt = if self.id_kw(0, "untyped") && self.is_id(1) {
                    self.adv();
                    None
                } else if self.is_id(0) && (self.at_k(1, ",") || self.at_k(1, ")") || self.at_k(1, "=") || self.at_k(1, "[")) {
                    None
                } else {
                    self.opt_dtype(true)?
                };
                let pn = self.ident()?;
                let ud = self.udims()?;
                if !ud.is_empty() {
                    return self.err(format!("let argument {}: unpacked dimensions are not supported", pn));
                }
                let default = if self.accept("=") { Some(self.expr()?) } else { None };
                ports.push(LetPort { dt, name: pn, default });
                if !self.accept(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        self.expect("=")?;
        let body = self.expr()?;
        self.expect(";")?;
        Ok(LetDecl { name, ports, body, loc: l })
    }

    /// a `let` among the declarations of a block or function
    fn local_let(&mut self) -> R<Decl> {
        let d = self.let_decl()?;
        let l = d.loc;
        let dt = DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: l };
        let name = d.name.clone();
        let init = Some(Expr { k: ExprKind::LetDef(std::rc::Rc::new(d)), loc: l });
        Ok(Decl { kind: DKind::Let, dt, name, udims: vec![], init, loc: l, is_const: false, automatic: false, is_static: false, drive: Default::default() })
    }

    /// package imports among the declarations of a block or function
    fn local_imports(&mut self) -> R<Vec<Decl>> {
        let l = self.loc();
        let mut out = Vec::new();
        for it in self.import()? {
            if let Item::Import(p, n, _) = it {
                let name = format!("{}::{}", p, n.as_deref().unwrap_or("*"));
                let dt = DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: l };
                out.push(Decl { kind: DKind::Import, dt, name, udims: vec![], init: None, loc: l, is_const: false, automatic: false, is_static: false, drive: Default::default() });
            }
        }
        Ok(out)
    }

    fn is_decl_start(&self) -> bool {
        if self.at_virtual_if() {
            return true;
        }
        match self.tok() {
            Tok::Kw(
                "logic" | "reg" | "bit" | "int" | "integer" | "byte" | "shortint" | "longint" | "time" | "automatic"
                | "static" | "var" | "enum" | "struct" | "union" | "string" | "const" | "real" | "realtime"
                | "shortreal" | "event" | "chandle",
            ) => true,
            Tok::Kw("type") => self.at_k(1, "("),
            Tok::Id(s) if self.is_type_name(s) && (self.at_k(1, "#") || self.at_k(1, "::")) => match self.scoped_chain_end(0) {
                Some(e) => self.is_id(e) || self.at_k(e, "[") && self.id_at(e - 1).map_or(false, |n| self.typedefs.contains(n)),
                None => false,
            },
            Tok::Id(s) if self.is_type_name(s) => self.is_id(1) || self.at_k(1, "[") || self.at_k(1, "signed") || self.at_k(1, "unsigned"),
            Tok::Id(_) if self.at_scoped_type(0) => match self.scoped_chain_end(0) {
                Some(e) => self.is_id(e) || self.at_k(e, "[") && self.id_at(e - 1).map_or(false, |n| self.typedefs.contains(n)),
                None => false,
            },
            _ => false,
        }
    }

    /// a drive strength "(strong0, weak1)" or charge strength "(small)"
    fn strength(&mut self) -> R<Option<(u8, u8)>> {
        fn level(t: &Tok) -> Option<(u8, u8)> {
            // (which value: 0 / 1 / 2 = charge, strength)
            let s = match t {
                Tok::Id(s) => s.as_str(),
                Tok::Kw(s) => s,
                _ => return None,
            };
            Some(match s {
                "supply0" => (0, 7),
                "supply1" => (1, 7),
                "strong0" => (0, 6),
                "strong1" => (1, 6),
                "pull0" => (0, 5),
                "pull1" => (1, 5),
                "weak0" => (0, 3),
                "weak1" => (1, 3),
                "highz0" => (0, 0),
                "highz1" => (1, 0),
                "large" => (2, 4),
                "medium" => (2, 2),
                "small" => (2, 1),
                _ => return None,
            })
        }
        if !self.at("(") || level(self.peek(1)).is_none() {
            return Ok(None);
        }
        self.adv();
        let (mut s0, mut s1) = (6u8, 6u8);
        loop {
            match level(self.tok()) {
                Some((0, x)) => s0 = x,
                Some((1, x)) => s1 = x,
                Some(_) => {}
                None => return self.err("bad strength"),
            }
            self.adv();
            if !self.accept(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(Some((s0, s1)))
    }

    /// delays after '#': a value or a parenthesized list of up to three (min:typ:max -> typ)
    fn delay3(&mut self) -> R<Vec<Expr>> {
        if !self.at("(") {
            return Ok(vec![self.delay_value()?]);
        }
        self.adv();
        let mut out = Vec::new();
        loop {
            out.push(self.mintypmax()?);
            if !self.accept(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(out)
    }

    /// after a net type keyword: an explicit data type follows (`wire logic`,
    /// `wire real`, `wire my_type`), not a range or the net's name
    fn net_data_type_follows(&self) -> bool {
        match self.peek(1) {
            Tok::Kw(k) => matches!(*k, "logic" | "real" | "realtime" | "shortreal" | "bit" | "reg" | "struct" | "union" | "enum" | "int" | "integer" | "byte" | "shortint" | "longint" | "time"),
            Tok::Id(n) => self.is_type_name(n) && !self.type_id_is_name(1),
            _ => false,
        }
    }

    fn decl(&mut self) -> R<Vec<Decl>> {
        let kind = if self.kw_in(NET_KWS) { DKind::Net } else { DKind::Var };
        let is_const = self.accept("const");
        let is_var = self.accept("var");
        let automatic = self.accept("automatic");
        let is_static = self.accept("static");
        let mut drive = Drive::default();
        let dt = if kind == DKind::Net && (self.at_k(1, "(") || self.at_k(1, "scalared") || self.at_k(1, "vectored") || self.net_data_type_follows()) {
            // net type, strength, then the data type
            let l = self.loc();
            let nk = match self.tok() {
                Tok::Kw(k) => *k,
                _ => unreachable!(),
            };
            self.adv();
            drive.strength = self.strength()?;
            let _ = self.accept("scalared") || self.accept("vectored");
            match self.opt_dtype(true)? {
                Some(mut d) => {
                    // logic is the default data type of a net: keep the net kind
                    if matches!(d.kind, TypeKind::Implicit | TypeKind::Base("logic")) {
                        d.kind = TypeKind::Base(nk);
                    }
                    d
                }
                None => DataType { kind: TypeKind::Base(nk), signed: None, packed: vec![], loc: l },
            }
        } else {
            match self.opt_decl_dtype(kind == DKind::Net)? {
                Some(d) => d,
                // `var [lifetime] name`: the implicit data type is logic
                None if is_var => DataType { kind: TypeKind::Base("logic"), signed: None, packed: vec![], loc: self.loc() },
                None => return self.err(format!("unexpected '{}'", tok_text(self.tok()))),
            }
        };
        if kind == DKind::Net && self.at("#") {
            self.adv();
            drive.delays = self.delay3()?;
        }
        let mut out = Vec::new();
        loop {
            let l = self.loc();
            let name = self.ident()?;
            self.declare(&name, false);
            let ud = self.udims()?;
            let init = if self.accept("=") { Some(self.expr()?) } else { None };
            out.push(Decl { kind, dt: dt.clone(), name, udims: ud, init, loc: l, is_const, automatic, is_static, drive: drive.clone() });
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(out)
    }

    // ---------------------------------------------------------------- statements
    fn lvalue(&mut self) -> R<Expr> {
        if self.at("{") && (self.at_k(1, "<<") || self.at_k(1, ">>")) {
            return self.primary();
        }
        if self.at("{") {
            let l = self.loc();
            self.adv();
            let mut items = vec![self.lvalue()?];
            while self.accept(",") {
                items.push(self.lvalue()?);
            }
            self.expect("}")?;
            return Ok(mk(ExprKind::Concat(items), l));
        }
        if self.at("'{") {
            let l = self.loc();
            self.adv();
            let items = self.pattern_items()?;
            return Ok(mk(ExprKind::Pattern(items), l));
        }
        let base = self.scoped_name()?;
        self.lv_postfix(base)
    }

    /// postfix for lvalues: selects and member access, but no calls
    fn lv_postfix(&mut self, mut e: Expr) -> R<Expr> {
        loop {
            let l = self.loc();
            if self.at("[") {
                self.adv();
                let a = self.expr()?;
                e = if self.accept(":") {
                    let b = self.expr()?;
                    self.expect("]")?;
                    mk(ExprKind::Range(Box::new(e), Box::new(a), Box::new(b)), l)
                } else if self.at("+:") || self.at("-:") {
                    let plus = self.at("+:");
                    self.adv();
                    let w = self.expr()?;
                    self.expect("]")?;
                    mk(ExprKind::IdxRange(Box::new(e), Box::new(a), Box::new(w), plus), l)
                } else {
                    self.expect("]")?;
                    mk(ExprKind::Index(Box::new(e), Box::new(a)), l)
                };
            } else if self.at(".") && self.is_member(1) {
                self.adv();
                let n = self.member_name()?;
                e = if n == "super" && matches!(&e.k, ExprKind::Id(t) if t == "this") { mk(ExprKind::Id(n), l) } else { mk(ExprKind::Member(Box::new(e), n), l) };
            } else {
                return Ok(e);
            }
        }
    }

    fn delay_value(&mut self) -> R<Expr> {
        if self.accept("(") {
            let e = self.mintypmax()?;
            self.expect(")")?;
            return Ok(e);
        }
        let l = self.loc();
        match self.tok().clone() {
            Tok::Num(s) => {
                self.adv();
                // a real number: fixed point or exponent form (`#1e3`, A.8.7)
                if s.contains('.') || ((s.contains('e') || s.contains('E')) && !s.contains('\'')) {
                    return Ok(mk(ExprKind::Real(s.replace('_', "").parse().unwrap_or(0.0)), l));
                }
                Ok(mk(ExprKind::Num(parse_number(l, &s)?), l))
            }
            Tok::Time(_) => self.primary(),
            Tok::Id(s) => {
                self.adv();
                if self.at("::") && self.is_id(1) {
                    // #pkg::name
                    self.adv();
                    let n = self.ident()?;
                    return Ok(mk(ExprKind::Scoped(s, n), l));
                }
                Ok(mk(ExprKind::Id(s), l))
            }
            _ => self.err("bad delay"),
        }
    }

    fn event_expr(&mut self) -> R<EventSpec> {
        if self.accept("*") {
            return Ok(EventSpec::Star);
        }
        if self.at("(*)") {
            unreachable!()
        }
        if !self.at("(") {
            // @ident or @hier.name
            let l = self.loc();
            let n = self.ident()?;
            let mut e = mk(ExprKind::Id(n), l);
            if self.at("::") && self.is_id(1) {
                // @pkg::event
                self.adv();
                let m = self.ident()?;
                if let ExprKind::Id(p) = e.k {
                    e = mk(ExprKind::Scoped(p, m), l);
                }
            }
            while self.at(".") && self.is_id(1) {
                self.adv();
                let m = self.ident()?;
                e = mk(ExprKind::Member(Box::new(e), m), l);
            }
            return Ok(EventSpec::Events(vec![(Edge::Any, e, None)]));
        }
        self.expect("(")?;
        if self.accept("*") {
            self.expect(")")?;
            return Ok(EventSpec::Star);
        }
        let mut evs = Vec::new();
        loop {
            let edge = match self.tok() {
                Tok::Kw("posedge") => {
                    self.adv();
                    Edge::Pos
                }
                Tok::Kw("negedge") => {
                    self.adv();
                    Edge::Neg
                }
                Tok::Kw("edge") => {
                    self.adv();
                    // IEEE 1800-2017 9.4.2: `edge` is posedge or negedge
                    let e = self.expr()?;
                    let iff = if self.accept("iff") { Some(self.expr()?) } else { None };
                    evs.push((Edge::Pos, e.clone(), iff.clone()));
                    evs.push((Edge::Neg, e, iff));
                    if !(self.accept("or") || self.accept(",")) {
                        break;
                    }
                    continue;
                }
                _ => Edge::Any,
            };
            let e = self.expr()?;
            let iff = if self.accept("iff") { Some(self.expr()?) } else { None };
            evs.push((edge, e, iff));
            if !(self.accept("or") || self.accept(",")) {
                break;
            }
        }
        self.expect(")")?;
        Ok(EventSpec::Events(evs))
    }

    fn timing(&mut self) -> R<Option<Timing>> {
        if self.at("#") && self.at_k(1, "#") {
            // cycle delay ##n (IEEE 1800-2017 14.11)
            self.adv();
            self.adv();
            return Ok(Some(Timing::Cycle(Box::new(self.delay_value()?))));
        }
        if self.accept("#") {
            return Ok(Some(Timing::Delay(self.delay_value()?)));
        }
        if self.accept("@") {
            return Ok(Some(Timing::Event(self.event_expr()?)));
        }
        Ok(None)
    }

    /// `[label:] assert|assume|cover #0|final (`
    fn is_deferred_assertion_item(&self) -> bool {
        let k = if self.is_id(0) && self.at_k(1, ":") { 2 } else { 0 };
        matches!(self.peek(k), Tok::Kw("assert" | "assume" | "cover")) && (self.at_k(k + 1, "#") || self.at_k(k + 1, "final"))
    }

    pub fn stmt(&mut self) -> R<Stmt> {
        let l = self.loc();
        let mks = |s| Stmt { s, loc: l };
        // labelled statement  name: stmt
        if self.is_id(0) && self.at_k(1, ":") && !self.at_k(2, ":") {
            let name = self.ident()?;
            self.adv();
            if self.is_id(0) && self.at_k(1, ":") && !self.at_k(2, ":") {
                return self.err("a statement has more than one label");
            }
            // a label and a block name are exclusive (IEEE 1800-2017 9.3.5)
            if (self.at("begin") || self.at("fork")) && self.at_k(1, ":") {
                return self.err(format!("block labelled {} also has a block name", name));
            }
            let s = self.stmt()?;
            return Ok(match s.s {
                StmtKind::Block(None, d, b) => Stmt { s: StmtKind::Block(Some(name), d, b), loc: s.loc },
                // the label of an immediate assertion names the assertion and
                // creates a named block around it (IEEE 1800-2017 16.3), so
                // `disable label` and `label.action_block.x` work
                StmtKind::Assert(c, p, f, k, _) => {
                    let a = Stmt { s: StmtKind::Assert(c, p, f, k, Some(name.clone())), loc: s.loc };
                    Stmt { s: StmtKind::Block(Some(name), vec![], vec![a]), loc: s.loc }
                }
                StmtKind::ConcAssert(mut a) => {
                    a.label = Some(name);
                    Stmt { s: StmtKind::ConcAssert(a), loc: s.loc }
                }
                other => Stmt { s: StmtKind::Block(Some(name), vec![], vec![Stmt { s: other, loc: s.loc }]), loc: l },
            });
        }
        if self.at_checker_inst() {
            let mut v: Vec<Stmt> = self.checker_inst()?.into_iter().map(|c| mks(StmtKind::Checker(std::rc::Rc::new(c)))).collect();
            return Ok(if v.len() == 1 { v.pop().unwrap() } else { mks(StmtKind::Block(None, vec![], v)) });
        }
        if (self.at("expect") || self.id_kw(0, "expect")) && self.at_k(1, "(") {
            return Ok(mks(StmtKind::ConcAssert(Box::new(self.sva_expect()?))));
        }
        let t = self.tok().clone();
        match t {
            Tok::Kw(q @ ("unique" | "priority" | "unique0")) => {
                self.adv();
                let s = self.stmt()?;
                Ok(match s.s {
                    StmtKind::If(..) | StmtKind::Case(..) | StmtKind::CaseMatches(..) => mks(StmtKind::Qualified(q, Box::new(s))),
                    _ => s,
                })
            }
            Tok::Kw("begin") => self.block(),
            _ if self.word_k(0, "randcase") => {
                self.adv();
                self.randcase(l)
            }
            _ if self.word_k(0, "randsequence") => {
                self.adv();
                self.randsequence(l)
            }
            Tok::Kw("fork") => {
                self.adv();
                let name = if self.accept(":") { Some(self.ident()?) } else { None };
                let mut decls = Vec::new();
                let mut stmts = Vec::new();
                while !(self.at("join") || self.at("join_any") || self.at("join_none")) {
                    if self.is_decl_start() && stmts.is_empty() {
                        decls.extend(self.decl_or_skip()?);
                    } else {
                        stmts.push(self.stmt_or_skip()?);
                    }
                }
                let kind = match self.tok() {
                    Tok::Kw(k) => *k,
                    _ => unreachable!(),
                };
                self.adv();
                self.end_label();
                Ok(mks(StmtKind::Fork(kind, name, decls, stmts)))
            }
            Tok::Kw("if") => {
                self.adv();
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                let th = self.stmt_or_null()?;
                let el = if self.accept("else") { Some(Box::new(self.stmt_or_null()?)) } else { None };
                Ok(mks(StmtKind::If(c, Box::new(th), el)))
            }
            Tok::Kw(k @ ("case" | "casez" | "casex")) => {
                self.adv();
                self.expect("(")?;
                let e = self.expr()?;
                self.expect(")")?;
                let kind = if self.accept("inside") {
                    CaseKind::Inside
                } else {
                    match k {
                        "casez" => CaseKind::Casez,
                        "casex" => CaseKind::Casex,
                        _ => CaseKind::Case,
                    }
                };
                if kind != CaseKind::Inside && self.accept("matches") {
                    // case_pattern_item: pattern [&&& expression] : statement (12.6.1)
                    let mut items = Vec::new();
                    while !self.accept("endcase") {
                        if self.accept("default") {
                            let _ = self.accept(":");
                            items.push((None, self.stmt_or_null()?));
                        } else {
                            let p = self.pattern()?;
                            let g = if self.accept("&&&") { Some(self.expr()?) } else { None };
                            self.expect(":")?;
                            items.push((Some((p, g)), self.stmt_or_null()?));
                        }
                    }
                    return Ok(mks(StmtKind::CaseMatches(kind, e, items)));
                }
                let mut items = Vec::new();
                while !self.accept("endcase") {
                    if self.accept("default") {
                        let _ = self.accept(":");
                        items.push((None, self.stmt_or_null()?));
                    } else {
                        let mut vals = vec![if kind == CaseKind::Inside { self.range_or_expr()? } else { self.expr()? }];
                        while self.accept(",") {
                            vals.push(if kind == CaseKind::Inside { self.range_or_expr()? } else { self.expr()? });
                        }
                        self.expect(":")?;
                        items.push((Some(vals), self.stmt_or_null()?));
                    }
                }
                Ok(mks(StmtKind::Case(kind, e, items)))
            }
            Tok::Kw("for") => {
                self.adv();
                self.expect("(")?;
                let mut init = Vec::new();
                let mut decls = Vec::new();
                if !self.at(";") {
                    // after a declaration, `, name = value` declares another
                    // variable of the same type (for_variable_declaration)
                    let mut prev: Option<DataType> = None;
                    loop {
                        let is_decl = self.at("var") || self.is_decl_start();
                        if is_decl || (prev.is_some() && self.is_id(0) && self.at_k(1, "=")) {
                            self.sv_only("a declaration in a for loop");
                            let dt = if is_decl {
                                let _ = self.accept("var") || self.accept("automatic");
                                self.data_type()?
                            } else {
                                prev.clone().unwrap()
                            };
                            prev = Some(dt.clone());
                            let n = self.ident()?;
                            self.expect("=")?;
                            let v = self.expr()?;
                            decls.push(Decl {
                                kind: DKind::Var,
                                dt,
                                name: n.clone(),
                                udims: vec![],
                                init: None,
                                loc: l,
                                is_const: false,
                                automatic: true,
                                is_static: false,
                                drive: Drive::default(),
                            });
                            init.push(mks(StmtKind::Assign(mk(ExprKind::Id(n), l), v, false, None)));
                        } else {
                            init.push(self.simple_assign(false)?);
                        }
                        if !self.accept(",") {
                            break;
                        }
                    }
                }
                self.expect(";")?;
                let cond = if self.at(";") { None } else { Some(self.expr()?) };
                self.expect(";")?;
                let mut step = Vec::new();
                if !self.at(")") {
                    loop {
                        step.push(self.simple_assign(false)?);
                        if !self.accept(",") {
                            break;
                        }
                    }
                }
                self.expect(")")?;
                let body = self.stmt_or_null()?;
                let f = mks(StmtKind::For(init, cond, step, Box::new(body)));
                if !decls.is_empty() {
                    Ok(mks(StmtKind::Block(None, decls, vec![f])))
                } else {
                    Ok(f)
                }
            }
            Tok::Kw("foreach") => {
                self.adv();
                self.expect("(")?;
                // arr[i, j]
                let al = self.loc();
                let mut arr = self.scoped_name()?;
                loop {
                    if self.at(".") && self.is_member(1) {
                        self.adv();
                        let m = self.member_name()?;
                        arr = mk(ExprKind::Member(Box::new(arr), m), al);
                    } else if self.at("[") && !self.at_k(self.bracket_close(0).unwrap_or(0), ")") {
                        self.adv();
                        let ix = self.expr()?;
                        self.expect("]")?;
                        arr = mk(ExprKind::Index(Box::new(arr), Box::new(ix)), al);
                    } else {
                        break;
                    }
                }
                self.expect("[")?;
                let mut vars = Vec::new();
                loop {
                    if self.at(",") || self.at("]") {
                        vars.push(None);
                    } else {
                        vars.push(Some(self.ident()?));
                    }
                    if !self.accept(",") {
                        break;
                    }
                }
                self.expect("]")?;
                self.expect(")")?;
                let body = self.stmt_or_null()?;
                Ok(mks(StmtKind::Foreach(arr, vars, Box::new(body))))
            }
            Tok::Kw("while") => {
                self.adv();
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                Ok(mks(StmtKind::While(c, Box::new(self.stmt_or_null()?))))
            }
            Tok::Kw("do") => {
                self.adv();
                let body = self.stmt_or_null()?;
                self.expect("while")?;
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                self.expect(";")?;
                Ok(mks(StmtKind::DoWhile(Box::new(body), c)))
            }
            Tok::Kw("repeat") => {
                self.adv();
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                Ok(mks(StmtKind::Repeat(c, Box::new(self.stmt_or_null()?))))
            }
            Tok::Kw("forever") => {
                self.adv();
                Ok(mks(StmtKind::Forever(Box::new(self.stmt_or_null()?))))
            }
            Tok::Id(ref s) if s == "wait_order" && self.at_k(1, "(") => {
                // wait_order (e1, e2, ...) [pass] [else fail] (15.5.4):
                // wait for any event not triggered yet; one triggered ahead
                // of the next expected one fails the wait
                self.adv();
                self.expect("(")?;
                let mut evs = vec![self.expr()?];
                while self.accept(",") {
                    evs.push(self.expr()?);
                }
                self.expect(")")?;
                let null = Stmt { s: StmtKind::Null, loc: l };
                let (pass, fail) = if self.accept("else") {
                    (null.clone(), self.stmt_or_null()?)
                } else {
                    let p = self.stmt_or_null()?;
                    let f = if self.accept("else") {
                        self.stmt_or_null()?
                    } else {
                        let msg = mk(ExprKind::Str("wait_order: events triggered out of order".into()), l);
                        mks(StmtKind::SysTask("$error".into(), vec![Some(msg)]))
                    };
                    (p, f)
                };
                let mut body = pass;
                for i in (0..evs.len()).rev() {
                    let wait = mks(StmtKind::Timed(Timing::Event(EventSpec::Events(evs[i..].iter().map(|e| (Edge::Any, e.clone(), None)).collect())), Box::new(null.clone())));
                    let ahead = evs[i + 1..].iter().map(|e| mk(ExprKind::Member(Box::new(e.clone()), "triggered".into()), l)).reduce(|a, b| mk(ExprKind::Binop("||", Box::new(a), Box::new(b)), l));
                    let next = match ahead {
                        Some(c) => mks(StmtKind::If(c, Box::new(fail.clone()), Some(Box::new(body)))),
                        None => body,
                    };
                    body = mks(StmtKind::Block(None, vec![], vec![wait, next]));
                }
                Ok(body)
            }
            Tok::Kw("wait") => {
                self.adv();
                if self.accept("fork") {
                    self.expect(";")?;
                    return Ok(mks(StmtKind::WaitFork));
                }
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                Ok(mks(StmtKind::Wait(c, Box::new(self.stmt_or_null()?))))
            }
            Tok::Kw("return") => {
                self.adv();
                let e = if self.at(";") { None } else { Some(self.expr()?) };
                self.expect(";")?;
                Ok(mks(StmtKind::Return(e)))
            }
            Tok::Kw("break") => {
                self.adv();
                self.expect(";")?;
                Ok(mks(StmtKind::Break))
            }
            Tok::Kw("continue") => {
                self.adv();
                self.expect(";")?;
                Ok(mks(StmtKind::Continue))
            }
            Tok::Kw(k @ ("force" | "assign")) => {
                self.adv();
                let lhs = self.lvalue()?;
                self.expect("=")?;
                let rhs = self.expr()?;
                self.expect(";")?;
                Ok(mks(StmtKind::Force(k, lhs, Some(rhs))))
            }
            Tok::Kw(k @ ("release" | "deassign")) => {
                self.adv();
                let lhs = self.lvalue()?;
                self.expect(";")?;
                Ok(mks(StmtKind::Force(k, lhs, None)))
            }
            Tok::Kw("disable") => {
                self.adv();
                if self.accept("fork") {
                    self.expect(";")?;
                    return Ok(mks(StmtKind::Disable("fork".into())));
                }
                // a (hierarchical) block or task name
                let mut n = self.ident()?;
                while self.accept(".") {
                    n.push('.');
                    n.push_str(&self.ident()?);
                }
                self.expect(";")?;
                Ok(mks(StmtKind::Disable(n)))
            }
            Tok::Kw("assert" | "assume" | "cover") if self.word_k(1, "property") || self.word_k(1, "sequence") => match self.sva_assertion()? {
                Some(Item::Assertion(a)) => Ok(mks(StmtKind::ConcAssert(a))),
                _ => Ok(mks(StmtKind::Null)),
            },
            Tok::Kw(k @ ("assert" | "assume" | "cover")) => {
                self.adv();
                // deferred assertions (IEEE 1800-2017 16.4): `#0` (observed) and `final`
                let k: &'static str = if self.accept("final") {
                    match k {
                        "assert" => "assert final",
                        "assume" => "assume final",
                        _ => "cover final",
                    }
                } else if self.at("#") {
                    self.adv();
                    match self.tok() {
                        Tok::Num(n) if n.trim() == "0" => {
                            self.adv();
                        }
                        _ => return self.err("expected 0 after '#' in a deferred assertion"),
                    }
                    match k {
                        "assert" => "assert #0",
                        "assume" => "assume #0",
                        _ => "cover #0",
                    }
                } else {
                    k
                };
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                let pass = if self.at("else") || self.at(";") { None } else { Some(Box::new(self.stmt()?)) };
                if pass.is_none() {
                    let _ = self.at(";") && { self.adv(); true };
                }
                let fail = if self.accept("else") { Some(Box::new(self.stmt_or_null()?)) } else { None };
                Ok(mks(StmtKind::Assert(c, pass, fail, k, None)))
            }
            Tok::Op("->") => {
                self.adv();
                // `->>`: a nonblocking trigger, with an optional delay
                let nb = self.accept(">");
                let delay = if nb && self.accept("#") { Some(self.delay_value()?) } else { None };
                // an event, a hierarchical / scoped / member name or an element: e, a.b.e, p::e, e[i], o.q[i]
                let e = self.lvalue()?;
                self.expect(";")?;
                Ok(mks(StmtKind::Trigger(e, nb, delay)))
            }
            Tok::Op("#") | Tok::Op("@") => {
                let tm = self.timing()?.unwrap();
                Ok(mks(StmtKind::Timed(tm, Box::new(self.stmt_or_null()?))))
            }
            Tok::Op(";") => {
                self.adv();
                Ok(mks(StmtKind::Null))
            }
            Tok::Sys(name) => {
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
                self.expect(";")?;
                Ok(mks(StmtKind::SysTask(name, args)))
            }
            Tok::Kw("void") if self.at_k(1, "'") => {
                self.i += 2;
                self.expect("(")?;
                let e = self.expr()?;
                self.expect(")")?;
                self.expect(";")?;
                match e.k {
                    ExprKind::Call(f, a) => Ok(mks(StmtKind::Call(*f, a))),
                    ExprKind::MethodCall(o, m, a) => Ok(mks(StmtKind::MethodCall(*o, m, a))),
                    ExprKind::SysCall(n, a) => Ok(mks(StmtKind::SysTask(n, a))),
                    k @ (ExprKind::With(..) | ExprKind::RandWith(..)) => Ok(mks(StmtKind::ExprStmt(mk(k, e.loc)))),
                    _ => self.err("void'() needs a function call"),
                }
            }
            _ => {
                if self.is_decl_start() {
                    return self.err("declarations must appear at the start of a block");
                }
                let s = self.simple_assign(true)?;
                self.expect(";")?;
                Ok(s)
            }
        }
    }

    fn stmt_or_null(&mut self) -> R<Stmt> {
        if self.at(";") {
            let l = self.loc();
            self.adv();
            Ok(Stmt { s: StmtKind::Null, loc: l })
        } else {
            self.stmt()
        }
    }

    fn block(&mut self) -> R<Stmt> {
        self.scoped(|p| p.block_in())
    }

    fn block_in(&mut self) -> R<Stmt> {
        let l = self.loc();
        self.expect("begin")?;
        let name = if self.accept(":") { Some(self.ident()?) } else { None };
        let mut decls = Vec::new();
        let mut stmts = Vec::new();
        // statement labels and block names declared in this block
        let mut labels: HashSet<String> = HashSet::new();
        while !self.at("end") {
            let lab = if self.is_id(0) && self.at_k(1, ":") && !self.at_k(2, ":") {
                self.id_at(0).map(|s| s.to_string())
            } else if (self.at("begin") || self.at("fork")) && self.at_k(1, ":") && self.is_id(2) {
                self.id_at(2).map(|s| s.to_string())
            } else {
                None
            };
            if let Some(lab) = lab {
                if !labels.insert(lab.clone()) {
                    return self.err(format!("{} is declared more than once in this block", lab));
                }
                if self.is_id(0) {
                    self.sv_only("a statement label");
                }
            }
            if self.at("typedef") && stmts.is_empty() {
                if let Some(d) = self.local_typedef()? {
                    decls.push(d);
                }
                continue;
            }
            if (self.at("parameter") || self.at("localparam")) && stmts.is_empty() {
                decls.extend(self.local_params()?);
                continue;
            }
            if self.at("import") && stmts.is_empty() {
                decls.extend(self.local_imports()?);
                continue;
            }
            if self.id_kw(0, "let") && self.is_id(1) && stmts.is_empty() {
                decls.push(self.local_let()?);
                continue;
            }
            if self.is_decl_start() && stmts.is_empty() {
                if name.is_none() {
                    self.sv_only("a declaration in an unnamed block");
                }
                decls.extend(self.decl_or_skip()?);
            } else {
                stmts.push(self.stmt_or_skip()?);
            }
        }
        self.expect("end")?;
        self.end_label();
        Ok(Stmt { s: StmtKind::Block(name, decls, stmts), loc: l })
    }

    fn simple_assign(&mut self, allow_call: bool) -> R<Stmt> {
        let l = self.loc();
        let mks = |s| Stmt { s, loc: l };
        if let Tok::Op(o @ ("++" | "--")) = self.tok() {
            let o = *o;
            self.adv();
            return Ok(mks(StmtKind::IncDec(self.lvalue()?, o)));
        }
        // a call: name(...); or name; or a.b.c(...); or obj.method(...)
        if allow_call && self.is_id(0) {
            let save = self.i;
            // try to parse an expression; if it is a call followed by ';', it's a call statement
            let target = {
                let mut j = 0;
                // scan simple hierarchical name
                loop {
                    if !self.is_id(j) {
                        break None;
                    }
                    if self.at_k(j + 1, ".") && self.is_id(j + 2) {
                        j += 2;
                        continue;
                    }
                    if let Some(e) = self.scoped_chain_end(j) {
                        if self.at_k(e, ".") && self.is_id(e + 1) {
                            j = e + 1;
                            continue;
                        }
                        break Some(e);
                    }
                    break Some(j + 1);
                }
            };
            if let Some(n) = target {
                if self.at_k(n, "(") || self.at_k(n, ";") {
                    let mut e = self.primary_call()?;
                    // a method call on the result: f().m(); q.pop_front().m();
                    if self.at(".") {
                        e = self.postfix(e)?;
                    }
                    if self.at(";") {
                        return Ok(match e.k {
                            ExprKind::Call(f, a) => mks(StmtKind::Call(*f, a)),
                            ExprKind::MethodCall(o, m, a) => mks(StmtKind::MethodCall(*o, m, a)),
                            ExprKind::With(c, w) => mks(StmtKind::ExprStmt(mk(ExprKind::With(c, w), l))),
                            ExprKind::RandWith(c, ids, w) => mks(StmtKind::ExprStmt(mk(ExprKind::RandWith(c, ids, w), l))),
                            other => mks(StmtKind::Call(mk(other, l), vec![])),
                        });
                    }
                    self.i = save;
                }
            }
        }
        let lhs = self.lvalue()?;
        // method call on a selected element: q[i].push_back(x);
        if let ExprKind::Member(ob, m) = &lhs.k {
            if self.at("(") || self.at(";") || self.word_k(0, "with") && self.at_k(1, "(") {
                let (ob, m) = (ob.clone(), m.clone());
                let args = if self.accept("(") { method_args(self.call_args()?, l) } else { vec![] };
                let e = self.with_clause(mk(ExprKind::MethodCall(ob, m, args), l))?;
                return Ok(match e.k {
                    ExprKind::MethodCall(o, m, a) => mks(StmtKind::MethodCall(*o, m, a)),
                    other => mks(StmtKind::ExprStmt(mk(other, l))),
                });
            }
        }
        match self.tok().clone() {
            Tok::Op(o @ ("++" | "--")) => {
                self.adv();
                Ok(mks(StmtKind::IncDec(lhs, o)))
            }
            Tok::Op(o) if ASSIGN_OPS.iter().any(|(a, _)| *a == o) => {
                self.adv();
                let op = ASSIGN_OPS.iter().find(|(a, _)| *a == o).unwrap().1;
                let rhs = self.expr()?;
                Ok(mks(StmtKind::OpAssign(lhs, op, rhs)))
            }
            Tok::Op(o @ ("=" | "<=")) => {
                self.adv();
                let delay = if self.at("#") || self.at("@") {
                    self.timing()?
                } else if self.accept("repeat") {
                    // repeat event control (IEEE 1800-2017 9.4.5)
                    self.expect("(")?;
                    let n = self.expr()?;
                    self.expect(")")?;
                    self.expect("@")?;
                    Some(Timing::Repeat(Box::new(n), self.event_expr()?))
                } else {
                    None
                };
                let rhs = self.expr()?;
                Ok(mks(StmtKind::Assign(lhs, rhs, o == "<=", delay)))
            }
            t => self.err(format!("expected assignment, got '{}'", tok_text(&t))),
        }
    }

    /// name / hier.name / pkg::name, optionally followed by a call
    fn primary_call(&mut self) -> R<Expr> {
        let l = self.loc();
        let mut e = self.scoped_name()?;
        loop {
            if self.at(".") && self.is_member(1) {
                self.adv();
                let m = self.member_name()?;
                if self.at("(") {
                    self.adv();
                    let args = self.call_args()?;
                    let args: Vec<Expr> = method_args(args, l);
                    // method call or hierarchical task call: decide in elab
                    e = mk(ExprKind::MethodCall(Box::new(e), m, args), l);
                    return self.with_clause(e);
                }
                // `this.super` is `super` (IEEE 1800-2017 8.15)
                e = if m == "super" && matches!(&e.k, ExprKind::Id(t) if t == "this") { mk(ExprKind::Id(m), l) } else { mk(ExprKind::Member(Box::new(e), m), l) };
                if self.id_kw(0, "with") {
                    return self.with_clause(e);
                }
            } else {
                break;
            }
        }
        if self.at("(") {
            self.adv();
            let args = self.call_args()?;
            return self.rand_with(mk(ExprKind::Call(Box::new(e), args), l));
        }
        self.rand_with(mk(ExprKind::Call(Box::new(e), vec![]), l))
    }

    // ---------------------------------------------------------------- module items
    fn param_assign(&mut self, dt: Option<DataType>, local: bool, is_type: bool) -> R<Param> {
        let l = self.loc();
        let name = self.ident()?;
        self.declare(&name, is_type);
        let udims = self.udims()?;
        if is_type {
            self.type_params.insert(name.clone());
            let tv = if self.accept("=") { Some(self.data_type()?) } else { None };
            return Ok(Param { name, dt: None, udims, val: None, local, is_type: true, type_val: tv, type_restrict: self.type_restrict, spec: false, loc: l });
        }
        let val = if self.accept("=") { Some(self.mintypmax()?) } else { None };
        Ok(Param { name, dt, udims, val, local, is_type: false, type_val: None, type_restrict: None, spec: false, loc: l })
    }

    fn module_item(&mut self) -> R<Vec<Item>> {
        let l = self.loc();
        let t = self.tok().clone();
        match t {
            Tok::Kw(d @ ("input" | "output" | "inout")) => {
                self.adv();
                // IEEE 1800-2017 23.2.2.3: a port without a data type
                // (implicit) is a net; an output with a data type is a variable
                let mut kind = DKind::Net;
                if self.kw_in(NET_KWS) {
                    self.adv();
                    kind = DKind::Net;
                }
                if self.accept("var") {
                    kind = DKind::Var;
                }
                if self.kw_in(VAR_TYPE_KWS) || d == "output" && (self.at("struct") || self.at("enum") || self.at("string") || self.is_id(0) && self.is_type_name(self.id_at(0).unwrap())) {
                    kind = DKind::Var;
                }
                let dt = self.opt_decl_dtype(true)?;
                let mut out = Vec::new();
                loop {
                    let n = self.ident()?;
                    self.declare(&n, false);
                    let ud = self.udims()?;
                    out.push(Item::Port(Port { dir: Some(d), kind, dt: dt.clone(), name: n, udims: ud, loc: l, iface: None, default: None , ext: None, members: vec![] }));
                    if !self.accept(",") {
                        break;
                    }
                }
                self.expect(";")?;
                Ok(out)
            }
            Tok::Kw(k @ ("parameter" | "localparam")) => {
                self.adv();
                let is_type = self.accept_type_kw();
                let dt = if is_type { None } else { self.opt_decl_dtype(false)? };
                let mut out = vec![Item::Param(self.param_assign(dt.clone(), k == "localparam", is_type)?)];
                while self.accept(",") {
                    out.push(Item::Param(self.param_assign(dt.clone(), k == "localparam", is_type)?));
                }
                self.expect(";")?;
                Ok(out)
            }
            Tok::Kw("typedef") => Ok(vec![self.typedef()?]),
            Tok::Id(_) if self.at_checker_decl() => Ok(vec![self.checker_decl()?]),
            Tok::Id(_) if self.at_checker_inst() => Ok(self.checker_inst()?.into_iter().map(|c| Item::CheckerInst(std::rc::Rc::new(c))).collect()),
            Tok::Id(_) if self.id_kw(0, "bind") => {
                // bind directive (IEEE 1800-2017 23.11)
                self.adv();
                let target = self.bind_path()?;
                let mut only = Vec::new();
                if self.accept(":") {
                    loop {
                        only.push(self.bind_path()?);
                        if !self.accept(",") {
                            break;
                        }
                    }
                }
                if self.at_checker_inst() {
                    let insts = self.checker_inst()?.into_iter().map(|c| Item::CheckerInst(std::rc::Rc::new(c))).collect();
                    return Ok(vec![Item::Bind(target, only, insts, l)]);
                }
                let insts = match self.instance()? {
                    i @ Item::Inst(_) => vec![i],
                    Item::GenBlock(b) => b.items,
                    _ => return Err(ParseError { loc: l, msg: "bad bind instantiation".into() }),
                };
                Ok(vec![Item::Bind(target, only, insts, l)])
            }
            Tok::Sys(ref n) if matches!(n.as_str(), "$fatal" | "$error" | "$warning" | "$info") => {
                // an elaboration severity task (IEEE 1800-2017 20.11)
                let name = match n.as_str() {
                    "$fatal" => "$fatal",
                    "$error" => "$error",
                    "$warning" => "$warning",
                    _ => "$info",
                };
                self.adv();
                let mut args = Vec::new();
                if self.accept("(") && !self.accept(")") {
                    loop {
                        args.push(self.expr()?);
                        if !self.accept(",") {
                            break;
                        }
                    }
                    self.expect(")")?;
                }
                self.expect(";")?;
                Ok(vec![Item::ElabTask(name, args, l)])
            }
            Tok::Kw("nettype") | Tok::Id(_) if self.at("nettype") || self.id_kw(0, "nettype") => {
                // user-defined nettype (IEEE 1800-2017 6.6.7)
                self.adv();
                let dt = self.data_type()?;
                let name = self.ident()?;
                let with = if self.accept("with") || self.id_kw(0, "with") {
                    if self.id_kw(0, "with") {
                        self.adv();
                    }
                    Some(self.scoped_name()?)
                } else {
                    None
                };
                self.expect(";")?;
                self.defined_types.insert(name.clone());
                self.typedefs.insert(name.clone());
                Ok(vec![Item::Nettype(name, dt, with, l)])
            }
            Tok::Kw("interconnect") | Tok::Id(_) if self.at("interconnect") || self.id_kw(0, "interconnect") => {
                // a generic interconnect net (6.6.8): parsed as a wire, its
                // (default) net type marks it typeless for elaboration
                self.toks[self.i].t = Tok::Kw("wire");
                let mut its = self.module_item()?;
                for it in &mut its {
                    if let Item::Decl(d) = it {
                        if matches!(d.dt.kind, TypeKind::Base("wire")) {
                            d.dt.kind = TypeKind::Base("interconnect");
                        }
                    }
                }
                Ok(its)
            }
            Tok::Id(_) if self.id_kw(0, "let") && self.is_id(1) => Ok(vec![Item::Let(std::rc::Rc::new(self.let_decl()?))]),
            Tok::Kw(k @ ("timeunit" | "timeprecision")) => {
                self.adv();
                let a = self.time_lit()?;
                let b = if k == "timeunit" && self.accept("/") { Some(self.time_lit()?) } else { None };
                self.expect(";")?;
                Ok(vec![if k == "timeunit" { Item::TimeUnit(Some(a), b) } else { Item::TimeUnit(None, Some(a)) }])
            }
            Tok::Kw("import") if matches!(self.peek(1), Tok::Str(_)) => Ok(vec![self.dpi_import()?]),
            Tok::Kw("export") if matches!(self.peek(1), Tok::Str(_)) => Ok(vec![self.dpi_export()?]),
            Tok::Kw("import") => self.import(),
            Tok::Kw("export") => self.export(),
            Tok::Kw("assign") => {
                self.adv();
                let mut drive = Drive::default();
                drive.strength = self.strength()?;
                if self.accept("#") {
                    drive.delays = self.delay3()?;
                }
                let mut out = Vec::new();
                loop {
                    let lhs = self.lvalue()?;
                    self.expect("=")?;
                    out.push(Item::ContAssign(lhs, self.expr()?, l, drive.clone()));
                    if !self.accept(",") {
                        break;
                    }
                }
                self.expect(";")?;
                Ok(out)
            }
            Tok::Kw(k @ ("always" | "always_comb" | "always_ff" | "always_latch")) => {
                self.adv();
                Ok(vec![Item::Always(k, self.stmt()?)])
            }
            Tok::Kw("initial") => {
                self.adv();
                Ok(vec![Item::Initial(self.stmt()?)])
            }
            Tok::Kw("final") => {
                self.adv();
                Ok(vec![Item::Final(self.stmt()?)])
            }
            Tok::Kw("function" | "task") => Ok(vec![Item::Func(self.func()?)]),
            _ if self.word_k(0, "constraint") || self.at("static") && self.word_k(1, "constraint") => Ok(vec![self.extern_constraint()?]),
            Tok::Id(_) if self.id_kw(0, "class") || (self.id_kw(0, "virtual") && self.word_k(1, "class")) => Ok(vec![Item::Class(std::rc::Rc::new(self.class_decl()?))]),
            Tok::Kw("interface") if self.word_k(1, "class") => Ok(vec![Item::Class(std::rc::Rc::new(self.class_decl()?))]),
            Tok::Kw(k @ ("module" | "program" | "interface")) if !self.scopes.is_empty() => {
                let kind = match k {
                    "module" => UnitKind::Module,
                    "program" => UnitKind::Program,
                    _ => UnitKind::Interface,
                };
                let tp = self.type_params.clone();
                let m = self.unit(kind);
                self.type_params = tp;
                Ok(vec![Item::Nested(std::rc::Rc::new(m?))])
            }
            Tok::Kw("generate") => {
                self.adv();
                let mut items = Vec::new();
                while !self.at("endgenerate") {
                    items.extend(self.item_or_skip()?);
                }
                self.adv();
                Ok(items)
            }
            Tok::Kw("genvar") => {
                self.adv();
                let mut names = vec![self.ident()?];
                while self.accept(",") {
                    names.push(self.ident()?);
                }
                self.expect(";")?;
                for n in &names {
                    self.declare(n, false);
                }
                Ok(vec![Item::Genvar(names)])
            }
            Tok::Kw("for") => Ok(vec![self.gen_for()?]),
            Tok::Kw("if") => Ok(vec![self.gen_if()?]),
            Tok::Kw("case") => Ok(vec![self.gen_case()?]),
            Tok::Kw("begin") => Ok(vec![Item::GenBlock(self.gen_block()?)]),
            Tok::Kw("modport") => {
                // modport name (input a, output b, .e(expr), import f, clocking cb, ...)
                self.adv();
                let mut mps = Vec::new();
                loop {
                    let ml = self.loc();
                    let n = self.ident()?;
                    self.expect("(")?;
                    let mut ports: Vec<(String, &'static str)> = Vec::new();
                    let mut dir: &'static str = "";
                    let mut depth = 1;
                    // at the start of a port item (after `(` or `,` at depth 1)
                    let mut start = true;
                    while depth > 0 {
                        if self.at("(") {
                            depth += 1;
                        } else if self.at(")") {
                            depth -= 1;
                        } else if matches!(self.tok(), Tok::Eof) {
                            return self.err("unterminated modport");
                        } else if depth == 1 {
                            match self.tok().clone() {
                                Tok::Kw(k @ ("input" | "output" | "inout" | "ref" | "import" | "export" | "clocking")) => {
                                    dir = k;
                                    start = true;
                                    self.adv();
                                    continue;
                                }
                                Tok::Op(",") => {
                                    start = true;
                                    self.adv();
                                    continue;
                                }
                                Tok::Op(".") if start => {
                                    if let Tok::Id(x) = self.peek(1).clone() {
                                        ports.push((x, dir));
                                    }
                                    start = false;
                                }
                                Tok::Id(x) if start => {
                                    ports.push((x, dir));
                                    start = false;
                                }
                                _ => start = false,
                            }
                        }
                        self.adv();
                    }
                    mps.push(ModportDecl { name: n, ports, loc: ml });
                    if !self.accept(",") {
                        break;
                    }
                }
                self.expect(";")?;
                Ok(vec![Item::Modport(mps)])
            }
            Tok::Kw("assert" | "assume" | "cover") | Tok::Id(_) if self.sva_is_assertion() => Ok(self.sva_assertion()?.into_iter().collect()),
            // a deferred immediate assertion as a module item: behaves as if in an
            // always_comb procedure (IEEE 1800-2017 16.4.3)
            Tok::Kw("assert" | "assume" | "cover") | Tok::Id(_) if self.is_deferred_assertion_item() => Ok(vec![Item::Always("always_comb", self.stmt()?)]),
            Tok::Id(_) if self.id_kw(0, "property") || self.id_kw(0, "sequence") => Ok(vec![self.sva_decl()?]),
            Tok::Id(_) if self.id_kw(0, "clocking") => Ok(vec![self.sva_clocking(false)?]),
            // global clocking (IEEE 1800-2017 14.14): a named clocking block
            Tok::Kw("global") | Tok::Id(_) if (self.at("global") || self.id_kw(0, "global")) && (self.at_k(1, "clocking") || self.id_kw(1, "clocking")) => {
                self.adv();
                Ok(vec![self.sva_clocking(true)?])
            }
            Tok::Kw("default") if self.word_k(1, "clocking") || self.at_k(1, "disable") => Ok(vec![self.sva_clocking(false)?]),
            Tok::Id(_) if self.id_kw(0, "covergroup") => Ok(vec![self.covergroup()?]),
            Tok::Op(";") => {
                self.adv();
                Ok(vec![])
            }
            Tok::Kw("defparam") => {
                self.adv();
                let mut out = Vec::new();
                loop {
                    let lhs = self.lvalue()?;
                    self.expect("=")?;
                    out.push(Item::Defparam(lhs, self.mintypmax()?, l));
                    if !self.accept(",") {
                        break;
                    }
                }
                self.expect(";")?;
                Ok(out)
            }
            Tok::Kw("specify") => self.specify_block(),
            Tok::Id(ref s) if s == "specparam" => self.specparams(),
            Tok::Kw("or") => self.gate("or".into()),
            Tok::Id(ref s) if GATES.contains(&s.as_str()) && !self.is_type_name(s) && (self.at_k(1, "(") || self.at_k(1, "#") || self.is_id(1)) => self.gate(s.clone()),
            Tok::Id(ref s)
                if !self.is_type_name(s)
                    && !self.at_scoped_type(0)
                    && (self.at_k(1, "#") || (self.is_id(1) && (self.at_k(2, "(") || self.at_k(2, "[")))) =>
            {
                // interface instance without ports, e.g. `bus_if b();` is covered by the "(" case
                Ok(vec![self.instance()?])
            }
            // a module, interface or primitive whose name is also a visible
            // type: `M [#(...)] name [dims] (` can only be an instance
            Tok::Id(_) if self.at_named_type_instance() => Ok(vec![self.instance()?]),
            _ => Ok(self.decl()?.into_iter().map(Item::Decl).collect()),
        }
    }

    /// gate primitive instances: gate [strength] [#delay] [name[range]] (terminals), ...;
    fn gate(&mut self, kind: String) -> R<Vec<Item>> {
        let l = self.loc();
        self.adv();
        let mut drive = Drive::default();
        drive.strength = self.strength()?;
        if self.accept("#") {
            drive.delays = self.delay3()?;
        }
        let mut insts = Vec::new();
        loop {
            let name = if self.is_id(0) { Some(self.ident()?) } else { None };
            let range = if self.at("[") {
                match self.range_()? {
                    (a, Some(b)) => Some((a, b)),
                    (a, None) => {
                        let z = mk(ExprKind::Num(parse_number(l, "0")?), l);
                        let one = mk(ExprKind::Num(parse_number(l, "1")?), l);
                        Some((z, mk(ExprKind::Binop("-", Box::new(a), Box::new(one)), l)))
                    }
                }
            } else {
                None
            };
            self.expect("(")?;
            let mut terms = Vec::new();
            if !self.at(")") {
                loop {
                    terms.push(self.expr()?);
                    if !self.accept(",") {
                        break;
                    }
                }
            }
            self.expect(")")?;
            insts.push((name, range, terms));
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(vec![Item::Gate(kind, drive, insts, l)])
    }

    fn time_lit(&mut self) -> R<i32> {
        match self.tok().clone() {
            Tok::Time(t) => {
                self.adv();
                match crate::lexer::time_exp(&t) {
                    Some(x) => Ok(x),
                    None => self.err(format!("bad time unit {}", t)),
                }
            }
            t => self.err(format!("expected a time literal, got '{}'", tok_text(&t))),
        }
    }

    fn skip_to_semi(&mut self) -> R<()> {
        let mut depth = 0i32;
        loop {
            match self.tok() {
                Tok::Eof => return self.err("unexpected end of file"),
                Tok::Op("(") | Tok::Op("[") | Tok::Op("{") | Tok::Kw("begin") => depth += 1,
                Tok::Op(")") | Tok::Op("]") | Tok::Op("}") | Tok::Kw("end") => depth -= 1,
                Tok::Op(";") if depth <= 0 => {
                    self.adv();
                    // `else` action of an assertion
                    if self.at("else") {
                        self.adv();
                        continue;
                    }
                    return Ok(());
                }
                _ => {}
            }
            self.adv();
        }
    }

    /// `"DPI-C"` / `"DPI"` after import / export
    fn dpi_spec(&mut self) -> R<()> {
        match self.tok().clone() {
            Tok::Str(s) if s == "DPI-C" || s == "DPI" => {
                self.adv();
                Ok(())
            }
            Tok::Str(s) => self.err(format!("unsupported foreign language interface \"{}\"", s)),
            _ => self.err("expected \"DPI-C\""),
        }
    }

    /// `[c_identifier =]` of a DPI import / export
    fn dpi_c_name(&mut self) -> R<Option<String>> {
        if self.is_id(0) && self.at_k(1, "=") {
            let n = self.ident()?;
            self.adv();
            return Ok(Some(n));
        }
        Ok(None)
    }

    /// import "DPI-C" [context | pure] [c_name =] function / task prototype;
    fn dpi_import(&mut self) -> R<Item> {
        let l = self.loc();
        self.expect("import")?;
        self.dpi_spec()?;
        let mut context = false;
        let mut pure_ = false;
        loop {
            if self.word_k(0, "context") {
                self.adv();
                context = true;
            } else if self.word_k(0, "pure") {
                self.adv();
                pure_ = true;
            } else {
                break;
            }
        }
        let c_name = self.dpi_c_name()?;
        if !self.at("function") && !self.at("task") {
            return self.err("expected function or task in a DPI import");
        }
        let mut func = self.func_p(true)?;
        func.automatic = true;
        let c_name = c_name.unwrap_or_else(|| func.name.clone());
        Ok(Item::DpiImport(std::rc::Rc::new(DpiImport { func, c_name, context, pure_, loc: l })))
    }

    /// export "DPI-C" [c_name =] function / task name;
    fn dpi_export(&mut self) -> R<Item> {
        let l = self.loc();
        self.expect("export")?;
        self.dpi_spec()?;
        let c_name = self.dpi_c_name()?;
        let is_task = match self.tok() {
            Tok::Kw("function") => false,
            Tok::Kw("task") => true,
            _ => return self.err("expected function or task in a DPI export"),
        };
        self.adv();
        let name = self.ident()?;
        self.expect(";")?;
        let c_name = c_name.unwrap_or_else(|| name.clone());
        Ok(Item::DpiExport { c_name, name, is_task, loc: l })
    }

    fn import(&mut self) -> R<Vec<Item>> {
        self.expect("import")?;
        let mut out = Vec::new();
        loop {
            let l = self.loc();
            let p = self.ident()?;
            self.expect("::")?;
            let n = if self.accept("*") { None } else { Some(self.ident()?) };
            if let Some(n) = &n {
                // an explicitly imported name has its kind in the package
                if let Some(k) = self.class_scopes.get(&p).and_then(|(_, m)| m.get(n)).copied() {
                    self.declare(n, k);
                }
            }
            out.push(Item::Import(p, n, l));
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(out)
    }

    /// a package export declaration (IEEE 1800-2017 26.6): `export p::n`
    /// imports n and makes it visible to the importers of this package;
    /// `export p::*` and `export *::*` do so for the wildcard imports
    fn export(&mut self) -> R<Vec<Item>> {
        self.expect("export")?;
        let mut out = Vec::new();
        loop {
            if self.accept("*") {
                self.expect("::")?;
                self.expect("*")?;
                out.push(Item::Export(None));
            } else {
                let l = self.loc();
                let p = self.ident()?;
                self.expect("::")?;
                if self.accept("*") {
                    out.push(Item::Export(Some(p)));
                } else {
                    let n = self.ident()?;
                    if let Some(k) = self.class_scopes.get(&p).and_then(|(_, m)| m.get(&n)).copied() {
                        self.declare(&n, k);
                    }
                    out.push(Item::Import(p, Some(n), l));
                }
            }
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(out)
    }

    /// a hierarchical instance path of a bind directive (`top.u_a[1].u_b`)
    fn bind_path(&mut self) -> R<String> {
        let mut p = self.ident()?;
        loop {
            if self.accept("[") {
                let l = self.loc();
                match self.tok().clone() {
                    Tok::Num(n) => {
                        self.adv();
                        p.push_str(&format!("[{}]", n));
                    }
                    _ => return Err(ParseError { loc: l, msg: "a bind target index must be a number".into() }),
                }
                self.expect("]")?;
            } else if self.accept(".") {
                p.push('.');
                p.push_str(&self.ident()?);
            } else {
                return Ok(p);
            }
        }
    }

    fn instance(&mut self) -> R<Item> {
        let l = self.loc();
        let mname = self.ident()?;
        let params = if self.accept("#") && !self.at("(") {
            // primitive instance delay: name #3 inst(...)
            vec![Conn::Positional(self.delay_value()?)]
        } else if self.i > 0 && matches!(self.toks[self.i - 1].t, Tok::Op("#")) {
            self.expect("(")?;
            let c = if self.at(")") { vec![] } else { self.conn_list(true)? };
            self.expect(")")?;
            c
        } else {
            vec![]
        };
        let mut out = Vec::new();
        loop {
            let il = self.loc();
            let iname = self.ident()?;
            self.declare(&iname, false);
            let range = if self.at("[") {
                let (a, b) = self.range_()?;
                Some(match b {
                    Some(b) => (a, b),
                    None => {
                        let z = mk(ExprKind::Num(parse_number(il, "0")?), il);
                        let one = mk(ExprKind::Num(parse_number(il, "1")?), il);
                        (z, mk(ExprKind::Binop("-", Box::new(a), Box::new(one)), il))
                    }
                })
            } else {
                None
            };
            self.expect("(")?;
            self.implicit_conns.clear();
            let conns = if self.at(")") { vec![] } else { self.conn_list(false)? };
            let implicit = std::mem::take(&mut self.implicit_conns);
            self.expect(")")?;
            // `.P()`: the parameter keeps its default (IEEE 1800-2017 23.10.2.2)
            let iparams = params
                .iter()
                .filter(|c| !matches!(c, Conn::Named(_, None)))
                .map(|c| match c {
                    Conn::Named(n, Some(e)) => Ok((Some(n.clone()), e.clone())),
                    Conn::Positional(e) => Ok((None, e.clone())),
                    _ => Err(ParseError { loc: l, msg: "bad parameter override".into() }),
                })
                .collect::<R<Vec<_>>>()?;
            out.push(Inst { mname: mname.clone(), params: iparams, iname, range, conns, implicit, loc: il });
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")?;
        if out.len() == 1 {
            Ok(Item::Inst(out.pop().unwrap()))
        } else {
            Ok(Item::GenBlock(GBlock { name: Some(String::new()), items: out.into_iter().map(Item::Inst).collect(), direct: false }))
        }
    }

    fn conn_list(&mut self, params: bool) -> R<Vec<Conn>> {
        let mut out = Vec::new();
        loop {
            if !params && (self.at(",") || self.at(")")) {
                out.push(Conn::Empty);
            } else if self.accept(".*") {
                out.push(Conn::Wild);
            } else if self.accept(".") {
                let l = self.loc();
                let n = self.ident()?;
                if self.accept("(") {
                    let e = if self.at(")") {
                        None
                    } else if params && (self.at_virtual_if() || self.at_type_start() && !self.is_value_id()) {
                        Some(self.type_or_cast(l)?)
                    } else {
                        Some(self.expr()?)
                    };
                    self.expect(")")?;
                    out.push(Conn::Named(n, e));
                } else {
                    if !params {
                        self.implicit_conns.push(n.clone());
                    }
                    out.push(Conn::Named(n.clone(), Some(mk(ExprKind::Id(n), l))));
                }
            } else if params && (self.at_virtual_if() || self.at_type_start() && !self.is_value_id()) {
                let l = self.loc();
                out.push(Conn::Positional(self.type_or_cast(l)?));
            } else {
                out.push(Conn::Positional(self.expr()?));
            }
            if !self.accept(",") {
                break;
            }
        }
        Ok(out)
    }

    fn func(&mut self) -> R<Func> {
        self.func_p(false)
    }

    /// a parameter value that starts like a data type: the type, or a cast
    /// to it (`int'(x)`, `logic [3:0]'(x)`) starting an expression
    fn type_or_cast(&mut self, l: Loc) -> R<Expr> {
        let save = self.i;
        let dt = self.data_type()?;
        if self.at("'") && self.at_k(1, "(") {
            self.i = save;
            return self.expr();
        }
        Ok(mk(ExprKind::Type(Box::new(dt)), l))
    }

    /// a function or task; `proto`: a prototype only (pure virtual / extern)
    fn func_p(&mut self, proto: bool) -> R<Func> {
        let l = self.loc();
        let is_task = self.at("task");
        self.adv();
        let over = self.override_specs()?;
        let automatic = self.accept("automatic");
        let _ = self.accept("static");
        // `C::m(` / `Outer::Inner::m(`: an out-of-class method without a return type
        let scoped_name = {
            let mut k = 0;
            while self.is_id(k) && self.at_k(k + 1, "::") {
                k += 2;
            }
            k > 0 && self.is_id(k) && (self.at_k(k + 1, "(") || self.at_k(k + 1, ";"))
        };
        let rtype = if is_task || self.accept("void") {
            None
        } else if scoped_name {
            Some(DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: l })
        } else if self.is_id(0) && (self.at_k(1, "(") || self.at_k(1, ";") || self.at_k(1, "::") && !self.is_type_name(self.id_at(0).unwrap())) {
            // implicit 1-bit return type (a name followed by `(` or `;` is the
            // function's name even when it is also a visible type name)
            Some(DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: l })
        } else {
            self.opt_dtype(true)?
        };
        let mut name = self.ident()?;
        let mut cls = None;
        // out-of-class method body `function C::m`
        // (nested classes: `function Outer::Inner::m`, class "Outer::Inner")
        let outer_tparams = self.type_params.clone();
        while self.accept("::") {
            if let Some(t) = self.class_tparams.get(&name) {
                self.type_params.extend(t.iter().cloned());
            }
            cls = Some(match cls {
                Some(c) => format!("{}::{}", c, name),
                None => name,
            });
            name = self.ident()?;
        }
        if cls.is_none() {
            self.declare_sub(&name);
        }
        if over != 0 {
            if self.cur_class.is_none() || cls.is_some() || name == "new" {
                return Err(ParseError { loc: l, msg: format!("override specifiers are not allowed on {}", name) });
            }
            self.overs.push((name.clone(), false, over, l));
        }
        let outer_class = self.cur_class.clone();
        if cls.is_some() {
            self.cur_class = cls.clone();
        }
        let r = self.scoped(|p| p.func_rest(l, is_task, automatic, rtype, name, cls, proto));
        self.type_params = outer_tparams;
        self.cur_class = outer_class;
        r
    }

    /// `:initial`, `:extends`, `:final` after `function`, `task`,
    /// `constraint` or `class` (IEEE 1800-2023 8.20)
    fn override_specs(&mut self) -> R<u8> {
        let mut o = 0;
        while self.at(":") {
            let bit = [("initial", OVER_INITIAL), ("extends", OVER_EXTENDS), ("final", OVER_FINAL)].iter().find(|(n, _)| self.word_k(1, n)).map(|x| x.1);
            let Some(bit) = bit else { break };
            if o & bit != 0 || (o | bit) & 3 == 3 || o & OVER_FINAL != 0 {
                return self.err("wrong combination of override specifiers");
            }
            o |= bit;
            self.i += 2;
        }
        Ok(o)
    }

    #[allow(clippy::too_many_arguments)]
    fn func_rest(&mut self, l: Loc, is_task: bool, automatic: bool, rtype: Option<DataType>, name: String, cls: Option<String>, proto: bool) -> R<Func> {
        let rtype = if name == "new" { None } else { rtype };
        let mut args = Vec::new();
        let mut decls = Vec::new();
        let default_dt = DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: l };
        if self.accept("(") {
            let mut d = "input";
            let mut refk = 0u8;
            let mut dt = default_dt.clone();
            while !self.at(")") {
                if name == "new" && self.at("default") {
                    let l = self.loc();
                    self.adv();
                    if args.iter().any(|a: &FuncArg| a.name == DEFAULT_ARGS) {
                        return Err(ParseError { loc: l, msg: "a constructor has one default argument".into() });
                    }
                    args.push(FuncArg { dir: "input", refk: 0, dt: default_dt.clone(), name: DEFAULT_ARGS.into(), udims: vec![], default: None });
                    if !self.accept(",") {
                        break;
                    }
                    continue;
                }
                match self.tok().clone() {
                    Tok::Kw(k @ ("input" | "output" | "inout" | "ref")) => {
                        self.adv();
                        d = if k == "ref" { "inout" } else { k };
                        refk = (k == "ref") as u8;
                        if refk > 0 && self.accept("static") {
                            refk |= REF_STATIC;
                        }
                        let _ = self.accept("var");
                        dt = self.opt_decl_dtype(true)?.unwrap();
                    }
                    Tok::Kw("const") if self.at_k(1, "ref") => {
                        self.i += 2;
                        d = "input";
                        refk = 2;
                        if self.accept("static") {
                            refk |= REF_STATIC;
                        }
                        dt = self.opt_decl_dtype(true)?.unwrap();
                    }
                    _ => {
                        // a new type without direction keeps the previous direction
                        if !(self.is_id(0) && (self.at_k(1, ",") || self.at_k(1, ")") || self.at_k(1, "=") || self.at_k(1, "["))) {
                            if let Some(t) = self.opt_dtype(false)? {
                                dt = t;
                            }
                        }
                    }
                }
                let n = self.ident()?;
                self.declare(&n, false);
                let ud = self.udims()?;
                let default = if self.accept("=") { Some(self.expr()?) } else { None };
                args.push(FuncArg { dir: d, refk, dt: dt.clone(), name: n, udims: ud, default });
                if !self.accept(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        self.expect(";")?;
        let mut stmts = Vec::new();
        if proto {
            return Ok(Func { name, rtype, args, decls, body: stmts, is_task, automatic: true, loc: l, cls });
        }
        let endkw = if is_task { "endtask" } else { "endfunction" };
        while !self.at(endkw) {
            match self.tok().clone() {
                Tok::Kw(k @ ("input" | "output" | "inout")) => {
                    self.adv();
                    let dt = self.opt_decl_dtype(true)?.unwrap();
                    loop {
                        let n = self.ident()?;
                        self.declare(&n, false);
                        let ud = self.udims()?;
                        args.push(FuncArg { dir: k, refk: 0, dt: dt.clone(), name: n, udims: ud, default: None });
                        if !self.accept(",") {
                            break;
                        }
                    }
                    self.expect(";")?;
                }
                Tok::Kw("typedef") if stmts.is_empty() => {
                    if let Some(d) = self.local_typedef()? {
                        decls.push(d);
                    }
                }
                Tok::Kw("parameter" | "localparam") if stmts.is_empty() => decls.extend(self.local_params()?),
                Tok::Kw("import") if stmts.is_empty() => decls.extend(self.local_imports()?),
                Tok::Id(_) if self.id_kw(0, "let") && self.is_id(1) && stmts.is_empty() => decls.push(self.local_let()?),
                _ => {
                    if self.is_decl_start() && stmts.is_empty() {
                        decls.extend(self.decl_or_skip()?);
                    } else {
                        stmts.push(self.stmt_or_skip()?);
                    }
                }
            }
        }
        self.expect(endkw)?;
        self.end_label();
        Ok(Func { name, rtype, args, decls, body: stmts, is_task, automatic, loc: l, cls })
    }

    fn gen_items(&mut self) -> R<GBlock> {
        if self.at("begin") {
            self.gen_block()
        } else {
            let items = self.scoped(|p| p.module_item())?;
            let direct = matches!(items.as_slice(), [Item::GenIf(..) | Item::GenCase(..)]);
            Ok(GBlock { name: None, items, direct })
        }
    }

    fn gen_block(&mut self) -> R<GBlock> {
        self.scoped(|p| p.gen_block_in())
    }

    fn gen_block_in(&mut self) -> R<GBlock> {
        self.expect("begin")?;
        let name = if self.accept(":") { Some(self.ident()?) } else { None };
        let mut items = Vec::new();
        while !self.at("end") {
            items.extend(self.item_or_skip()?);
        }
        self.expect("end")?;
        self.end_label();
        Ok(GBlock { name, items, direct: false })
    }

    fn gen_for(&mut self) -> R<Item> {
        let l = self.loc();
        self.expect("for")?;
        self.expect("(")?;
        let _ = self.accept("genvar");
        let var = self.ident()?;
        self.expect("=")?;
        let init = self.expr()?;
        self.expect(";")?;
        let cond = self.expr()?;
        self.expect(";")?;
        let sl = self.loc();
        let one = mk(ExprKind::Num(parse_number(sl, "1")?), sl);
        let vid = mk(ExprKind::Id(var.clone()), sl);
        let step = match self.tok().clone() {
            Tok::Op(o @ ("++" | "--")) => {
                self.adv();
                self.ident()?;
                mk(ExprKind::Binop(if o == "++" { "+" } else { "-" }, Box::new(vid), Box::new(one)), sl)
            }
            _ => {
                self.ident()?;
                match self.tok().clone() {
                    Tok::Op(o @ ("++" | "--")) => {
                        self.adv();
                        mk(ExprKind::Binop(if o == "++" { "+" } else { "-" }, Box::new(vid), Box::new(one)), sl)
                    }
                    Tok::Op("=") => {
                        self.adv();
                        self.expr()?
                    }
                    Tok::Op(o) if ASSIGN_OPS.iter().any(|(a, _)| *a == o) => {
                        self.adv();
                        let op = ASSIGN_OPS.iter().find(|(a, _)| *a == o).unwrap().1;
                        let r = self.expr()?;
                        mk(ExprKind::Binop(op, Box::new(vid), Box::new(r)), sl)
                    }
                    _ => return self.err("bad generate step"),
                }
            }
        };
        self.expect(")")?;
        let blk = self.gen_items()?;
        Ok(Item::GenFor(GenFor { var, init, cond, step, name: blk.name, items: blk.items, loc: l }))
    }

    fn gen_if(&mut self) -> R<Item> {
        self.expect("if")?;
        self.expect("(")?;
        let c = self.expr()?;
        self.expect(")")?;
        let t = self.gen_items()?;
        let e = if self.accept("else") { Some(self.gen_items()?) } else { None };
        Ok(Item::GenIf(c, t, e))
    }

    fn gen_case(&mut self) -> R<Item> {
        self.expect("case")?;
        self.expect("(")?;
        let e = self.expr()?;
        self.expect(")")?;
        let mut items = Vec::new();
        while !self.accept("endcase") {
            if self.accept("default") {
                let _ = self.accept(":");
                items.push((None, self.gen_items()?));
            } else {
                let mut vals = vec![self.expr()?];
                while self.accept(",") {
                    vals.push(self.expr()?);
                }
                self.expect(":")?;
                items.push((Some(vals), self.gen_items()?));
            }
        }
        Ok(Item::GenCase(e, items))
    }

    // ---------------------------------------------------------------- module header
    fn port_list(&mut self) -> R<Vec<Port>> {
        let mut ports = Vec::new();
        let mut cur_dir: Option<&'static str> = None;
        let mut cur_kind = DKind::Net;
        let mut cur_dt: Option<DataType> = None;
        let mut cur_iface: Option<(String, Option<String>)> = None;
        loop {
            let l = self.loc();
            match self.tok().clone() {
                // explicit port `.name(port_expression)` or an unnamed
                // concatenation `{a, b}` (IEEE 1800-2017 23.2.2.1)
                Tok::Op(o @ ("." | "{")) if cur_dir.is_none() => {
                    let ext = if o == "." {
                        self.adv();
                        let e = self.ident()?;
                        self.expect("(")?;
                        Some(e)
                    } else {
                        None
                    };
                    let mut members = Vec::new();
                    let name = if self.accept("{") {
                        loop {
                            members.push(self.ident()?);
                            if !self.accept(",") {
                                break;
                            }
                        }
                        self.expect("}")?;
                        ext.clone().unwrap_or_default()
                    } else if self.at(")") {
                        return self.err("an explicit port without a port expression is not supported");
                    } else {
                        self.ident()?
                    };
                    if ext.is_some() {
                        self.expect(")")?;
                    }
                    ports.push(Port { dir: None, kind: DKind::Net, dt: None, name, udims: vec![], loc: l, iface: None, default: None, ext, members });
                }
                Tok::Kw(d @ ("input" | "output" | "inout")) => {
                    self.adv();
                    cur_dir = Some(d);
                    cur_iface = None;
                    (cur_kind, cur_dt) = self.port_kind_dtype(d)?;
                    let n = self.ident()?;
                    self.declare(&n, false);
                    let ud = self.udims()?;
                    let default = if self.accept("=") { Some(self.expr()?) } else { None };
                    ports.push(Port { dir: cur_dir, kind: cur_kind, dt: cur_dt.clone(), name: n, udims: ud, loc: l, iface: None, default , ext: None, members: vec![] });
                }
                Tok::Id(s) if self.interfaces.contains(&s) && (self.is_id(1) || self.at_k(1, ".")) || (self.at_k(1, ".") && self.is_id(2) && self.is_id(3)) => {
                    // interface port: ifname [.modport] name [unpacked dimensions]
                    // (an interface name hides a same-named type here)
                    self.adv();
                    let mp = if self.accept(".") { Some(self.ident()?) } else { None };
                    cur_iface = Some((s, mp));
                    cur_dir = Some("interface");
                    let n = self.ident()?;
                    self.declare(&n, false);
                    let ud = self.udims()?;
                    ports.push(Port { dir: cur_dir, kind: DKind::Net, dt: None, name: n, udims: ud, loc: l, iface: cur_iface.clone(), default: None , ext: None, members: vec![] });
                }
                // the first port has a port kind or data type but no
                    // direction: it is an inout (IEEE 1800-2017 23.2.2.3)
                _ if cur_dir.is_none() && self.at_port_header() => {
                    cur_dir = Some("inout");
                    cur_iface = None;
                    (cur_kind, cur_dt) = self.port_kind_dtype("inout")?;
                    let n = self.ident()?;
                    self.declare(&n, false);
                    let ud = self.udims()?;
                    let default = if self.accept("=") { Some(self.expr()?) } else { None };
                    ports.push(Port { dir: cur_dir, kind: cur_kind, dt: cur_dt.clone(), name: n, udims: ud, loc: l, iface: None, default, ext: None, members: vec![] });
                }
                // a non-ANSI port name: declared by the port declaration in
                // the body (which may name a type in between)
                _ if cur_dir.is_none() => {
                    let n = self.ident()?;
                    ports.push(Port { dir: None, kind: DKind::Net, dt: None, name: n, udims: vec![], loc: l, iface: None, default: None , ext: None, members: vec![] });
                }
                _ => {
                    // a port kind or data type without a direction: the
                    // direction is inherited, the kind and type are not
                    if cur_iface.is_none() && self.at_port_header() {
                        // an input or inout that only gives a data type
                        // keeps the port kind of the previous port (a net
                        // by default, IEEE 1800-2017 23.2.2.3)
                        let prev = cur_kind;
                        let explicit = self.kw_in(NET_KWS) || self.at("var");
                        (cur_kind, cur_dt) = self.port_kind_dtype(cur_dir.unwrap_or("inout"))?;
                        if !explicit && cur_dir != Some("output") {
                            cur_kind = prev;
                        }
                    }
                    let n = self.ident()?;
                    self.declare(&n, false);
                    let ud = self.udims()?;
                    let default = if cur_iface.is_none() && self.accept("=") { Some(self.expr()?) } else { None };
                    ports.push(Port { dir: cur_dir, kind: cur_kind, dt: cur_dt.clone(), name: n, udims: ud, loc: l, iface: cur_iface.clone(), default, ext: None, members: vec![] });
                }
            }
            if !self.accept(",") {
                break;
            }
        }
        // the external port names are unique (IEEE 1800-2017 23.2.2.1); an
        // unnamed concatenation port has none
        let mut seen = std::collections::HashSet::new();
        for p in &ports {
            let n = match &p.ext {
                Some(e) => e,
                None if p.members.is_empty() => &p.name,
                None => continue,
            };
            if !seen.insert(n.clone()) {
                return Err(ParseError { loc: p.loc, msg: format!("port name {} is already defined", n) });
            }
        }
        Ok(ports)
    }

    /// at a port kind (net type or `var`) or a data type starting an ANSI port
    /// declaration (not a port name alone)
    fn at_port_header(&self) -> bool {
        self.kw_in(NET_KWS)
            || self.at("var")
            || self.kw_in(TYPE_KWS)
            || self.at("[")
            || self.at("signed")
            || self.at("unsigned")
            || self.kw_in(&["struct", "union", "enum", "string", "real", "realtime", "shortreal", "event"])
            || self.at_scoped_type(0)
            || self.is_id(0) && self.is_type_name(self.id_at(0).unwrap()) && !self.type_id_is_name(0)
            || self.is_id(0) && self.is_id(1)
    }

    /// the port kind and data type of an ANSI port declaration with
    /// direction `d` (IEEE 1800-2017 23.2.2.3)
    fn port_kind_dtype(&mut self, d: &str) -> R<(DKind, Option<DataType>)> {
        // an output with an implicit data type (none, or only a range or
        // signing) is a net; with an explicit data type, a variable
        let implicit = !(self.kw_in(VAR_TYPE_KWS) || self.at("var") || self.kw_in(&["struct", "union", "enum", "string", "real", "realtime", "shortreal", "event"]) || self.at_scoped_type(0)
            || self.is_id(0) && (self.is_id(1) || self.is_type_name(self.id_at(0).unwrap()) && !self.type_id_is_name(0)));
        let mut kind = if d == "output" && !implicit { DKind::Var } else { DKind::Net };
        if self.kw_in(NET_KWS) {
            self.adv();
            kind = DKind::Net;
        }
        if self.accept("var") {
            kind = DKind::Var;
        }
        if self.kw_in(VAR_TYPE_KWS) || self.at("struct") || self.at("enum") || self.at("string") {
            kind = DKind::Var;
        }
        if self.is_id(0) && self.is_type_name(self.id_at(0).unwrap()) && !self.type_id_is_name(0) {
            kind = DKind::Var;
        }
        Ok((kind, self.opt_decl_dtype(true)?))
    }

    /// primitive name (ports); declarations; [initial q = v;] table rows endtable endprimitive
    fn primitive(&mut self) -> R<Module> {
        let l = self.loc();
        let start = self.i;
        self.expect("primitive")?;
        let name = self.ident()?;
        let mut ports = Vec::new();
        let mut out_name: Option<String> = None;
        let mut sequential = false;
        let mut init = None;
        // IEEE 1800-2017 29.3: only the output of a sequential UDP (declared
        // `reg`) takes an initial value; each port is declared once
        let mut out_reg = false;
        let mut declared: Vec<String> = Vec::new();
        let mut declare = |p: &mut Self, n: &str| -> R<()> {
            if declared.iter().any(|d| d == n) {
                return p.err(format!("primitive port '{n}' is declared more than once"));
            }
            declared.push(n.to_string());
            Ok(())
        };
        self.expect("(")?;
        loop {
            // ANSI style: output [reg] q [= v], input a, b
            if self.accept("output") {
                if self.accept("reg") {
                    sequential = true;
                    out_reg = true;
                }
                let n = self.ident()?;
                declare(self, &n)?;
                if self.accept("=") {
                    if !out_reg {
                        return self.err("only a sequential primitive's `output reg` can have an initial value");
                    }
                    init = Some(self.expr()?);
                }
                out_name = Some(n.clone());
                ports.push(n);
            } else {
                let ansi = self.accept("input");
                let n = self.ident()?;
                if ansi {
                    declare(self, &n)?;
                }
                ports.push(n);
            }
            if !self.accept(",") {
                break;
            }
        }
        self.expect(")")?;
        self.expect(";")?;
        while !self.at("table") {
            match self.tok().clone() {
                Tok::Kw("output") => {
                    self.adv();
                    if self.accept("reg") {
                        sequential = true;
                        out_reg = true;
                    }
                    let n = self.ident()?;
                    declare(self, &n)?;
                    out_name = Some(n);
                    if self.accept("=") {
                        if !out_reg {
                            return self.err("only a sequential primitive's `output reg` can have an initial value");
                        }
                        init = Some(self.expr()?);
                    }
                    self.expect(";")?;
                }
                Tok::Kw("input") => {
                    self.adv();
                    loop {
                        let n = self.ident()?;
                        declare(self, &n)?;
                        if !self.accept(",") {
                            break;
                        }
                    }
                    self.expect(";")?;
                }
                Tok::Kw("reg") => {
                    self.adv();
                    let n = self.ident()?;
                    if out_reg || ports.first() != Some(&n) {
                        return self.err(format!("'{n}' must be the primitive's output to be declared reg"));
                    }
                    self.expect(";")?;
                    sequential = true;
                    out_reg = true;
                }
                Tok::Kw("initial") => {
                    self.adv();
                    let n = self.ident()?;
                    if !out_reg || out_name.as_deref() != Some(n.as_str()) {
                        return self.err("an initial statement in a primitive needs the output declared reg (a sequential primitive)");
                    }
                    self.expect("=")?;
                    init = Some(self.expr()?);
                    self.expect(";")?;
                }
                t => return self.err(format!("unexpected '{}' in primitive", tok_text(&t))),
            }
        }
        self.expect("table")?;
        let mut rows = Vec::new();
        while !self.accept("endtable") {
            let mut text = String::new();
            while !self.at(";") {
                if matches!(self.tok(), Tok::Eof) || self.at("endtable") {
                    return self.err("unterminated table row");
                }
                text.push_str(&tok_text(self.tok()));
                self.adv();
            }
            self.adv();
            let parts: Vec<&str> = text.split(':').collect();
            let syms = |t: &str| -> Vec<String> {
                let mut v = Vec::new();
                let b: Vec<char> = t.chars().collect();
                let mut k = 0;
                while k < b.len() {
                    if b[k] == '(' {
                        let e = (k..b.len()).find(|&j| b[j] == ')').unwrap_or(b.len() - 1);
                        v.push(b[k..=e].iter().collect());
                        k = e + 1;
                    } else {
                        v.push(b[k].to_ascii_lowercase().to_string());
                        k += 1;
                    }
                }
                v
            };
            let row = match parts.len() {
                2 => (syms(parts[0]), None, parts[1].chars().next().unwrap_or('x').to_ascii_lowercase()),
                3 => (syms(parts[0]), parts[1].chars().next().map(|c| c.to_ascii_lowercase()), parts[2].chars().next().unwrap_or('x').to_ascii_lowercase()),
                _ => return self.err(format!("bad table row '{}'", text)),
            };
            if row.1.is_some() {
                sequential = true;
            }
            rows.push(row);
        }
        if rows.is_empty() {
            return self.err("a primitive table must have at least one entry");
        }
        self.expect("endprimitive")?;
        // the output is the first port
        if let Some(o) = &out_name {
            if ports.first() != Some(o) {
                return self.err("the output must be the first port of a primitive");
            }
        }
        let udp = Udp { name: name.clone(), ports: ports.clone(), sequential, init, rows, loc: l };
        Ok(Module { kind: UnitKind::Primitive, name, params: vec![], ports: vec![], items: vec![], loc: l, ts: self.ts_at(start), udp: Some(udp), pull: None, unit_pos: None })
    }

    /// the `timescale in effect at token index i
    fn ts_at(&self, i: usize) -> Option<(i32, i32)> {
        let mut ts = None;
        for (k, t) in &self.ts_marks {
            if *k <= i {
                ts = *t;
            } else {
                break;
            }
        }
        ts
    }

    /// the `unconnected_drive in effect at token index i (Some(true): pull1)
    fn ud_at(&self, i: usize) -> Option<bool> {
        let mut ud = None;
        for (k, d) in &self.ud_marks {
            if *k <= i {
                ud = *d;
            } else {
                break;
            }
        }
        ud
    }

    /// the imports, parameter ports and ports of a design unit
    fn unit_header(&mut self, items: &mut Vec<Item>, params: &mut Vec<Param>, ports: &mut Vec<Port>, has_param_ports: &mut bool) -> R<()> {
        // package imports in the header
        while self.at("import") {
            items.extend(self.import()?);
        }
        *has_param_ports = self.at("#");
        if self.accept("#") {
            self.expect("(")?;
            if !self.at(")") {
                let mut local = false;
                let mut is_type = false;
                let mut dt: Option<DataType> = None;
                loop {
                    if self.at("localparam") || self.at("parameter") {
                        local = self.at("localparam");
                        self.adv();
                        is_type = self.accept_type_kw();
                        dt = if is_type { None } else { self.opt_dtype(false)? };
                    } else if self.accept_type_kw() {
                        is_type = true;
                        dt = None;
                    } else if !(self.is_id(0) && (self.at_k(1, "=") || self.at_k(1, ",") || self.at_k(1, ")"))) {
                        dt = self.opt_dtype(false)?;
                        // `[7:0] P` / `signed P` without `parameter`: not a parameter_port_declaration
                        if matches!(&dt, Some(DataType { kind: TypeKind::Implicit, .. })) {
                            return self.err("a parameter port with only a range or signing needs the `parameter` keyword");
                        }
                    }
                    params.push(self.param_assign(dt.clone(), local, is_type)?);
                    if !self.accept(",") {
                        break;
                    }
                }
            }
            self.expect(")")?;
        }
        *ports = if self.accept("(") {
            let ps = if self.at(")") { vec![] } else { self.port_list()? };
            self.expect(")")?;
            ps
        } else {
            vec![]
        };
        self.expect(";")
    }

    fn unit(&mut self, kind: UnitKind) -> R<Module> {
        self.scoped(|p| p.unit_in(kind))
    }

    fn unit_in(&mut self, kind: UnitKind) -> R<Module> {
        let l = self.loc();
        let start = self.i;
        self.adv();
        let unit_automatic = self.accept("automatic");
        let _ = unit_automatic || self.accept("static");
        let name = self.ident()?;
        let endkw = match kind {
            UnitKind::Module => "endmodule",
            UnitKind::Interface => "endinterface",
            UnitKind::Package => "endpackage",
            UnitKind::Primitive => "endprimitive",
            UnitKind::Program => "endprogram",
            UnitKind::Checker => "endchecker",
            UnitKind::Config => "endconfig",
        };
        if kind == UnitKind::Interface {
            self.interfaces.insert(name.clone());
        }
        self.type_params.clear();
        let mut items = Vec::new();
        let mut params = Vec::new();
        let mut ports = Vec::new();
        let mut has_param_ports = false;
        if let Err(e) = self.unit_header(&mut items, &mut params, &mut ports, &mut has_param_ports) {
            self.skip_header(e)?;
        }
        if kind == UnitKind::Package {
            self.packages.insert(name.clone());
        }
        while !self.at(endkw) {
            if matches!(self.tok(), Tok::Eof) {
                // (after another error, likely a consequence of it)
                return self.err(if crate::diag::count() > 0 { String::new() } else { format!("missing {}", endkw) });
            }
            items.extend(self.item_or_skip()?);
        }
        self.expect(endkw)?;
        self.end_label();
        if kind == UnitKind::Package {
            // the kinds of the package's names, for `pkg::name`
            if let Some(sc) = self.scopes.last() {
                self.class_scopes.insert(name.clone(), (None, sc.clone()));
            }
        }
        if unit_automatic {
            // `module automatic`: tasks and functions are automatic by default
            for it in items.iter_mut() {
                if let Item::Func(f) = it {
                    f.automatic = true;
                }
            }
        }
        if has_param_ports {
            // with a parameter port list (even an empty one), a `parameter`
            // in the body is a local parameter (IEEE 1800-2017 6.20.1)
            for it in items.iter_mut() {
                if let Item::Param(p) = it {
                    p.local = true;
                }
            }
        }
        static_lifetime_check(&items)?;
        let mut ts = self.ts_at(start);
        for it in &items {
            if let Item::TimeUnit(u, p) = it {
                let (cu, cp) = ts.unwrap_or((0, 0));
                let nu = u.unwrap_or(cu);
                ts = Some((nu, p.unwrap_or(if u.is_some() && ts.is_none() { nu } else { cp }).min(nu)));
            }
        }
        Ok(Module { kind, name, params, ports, items, loc: l, ts, udp: None, pull: self.ud_at(start), unit_pos: None })
    }

    /// Parse a whole compilation (all files). Items outside any module form the
    /// compilation-unit package "$unit", visible in every module.
    pub fn parse(&mut self) -> R<Vec<Module>> {
        let r = self.parse_units();
        // SystemVerilog syntax under a 1364 keyword set comes first
        match self.std_error.take() {
            Some((k, _)) if r.is_err() && k > self.i => r,
            Some((_, e)) => Err(e),
            None => r,
        }
    }

    /// one design unit or item of the compilation unit was not read
    fn skip_unit(&mut self, start: usize, e: ParseError) -> R<()> {
        self.scopes.truncate(1);
        self.recover(start, e, Level::Unit)?;
        // the end of a unit whose start was not understood
        while matches!(self.tok(), Tok::Kw("endmodule" | "endinterface" | "endpackage" | "endprogram" | "endprimitive")) {
            self.adv();
            self.end_label();
        }
        Ok(())
    }

    fn parse_units(&mut self) -> R<Vec<Module>> {
        let mut mods = Vec::new();
        let mut unit_items = Vec::new();
        let l0 = self.loc();
        // compilation-unit names declared so far, its subroutines, and
        // `$unit::name` references made before `name` was declared
        let mut unit_names: HashSet<String> = HashSet::new();
        let mut unit_subs: HashSet<String> = HashSet::new();
        let mut early_refs: Vec<(String, Loc)> = Vec::new();
        // compilation-unit items so far (all runs of them)
        let mut unit_seen = 0;
        // the compilation-unit scope
        self.scopes = vec![Default::default()];
        self.type_uses.clear();
        self.check_1364_tokens();
        self.find_checkers();
        // interface names, so that a port or instance can name an interface
        // declared later in the source (definitions are not ordered)
        for k in 0..self.toks.len().saturating_sub(2) {
            if matches!(self.toks[k].t, Tok::Kw("interface")) {
                if let Tok::Id(n) = &self.toks[k + 1].t {
                    if n != "class" {
                        self.interfaces.insert(n.clone());
                    }
                }
            }
        }
        while !matches!(self.tok(), Tok::Eof) {
            let i0 = self.i;
            let design_unit = self.at("module") || self.word_k(0, "macromodule") || self.at("program") || (self.at("interface") && !self.word_k(1, "class"));
            let r: R<()> = (|| {
                if self.at("module") || self.word_k(0, "macromodule") {
                    mods.push(Module { unit_pos: Some(unit_seen), ..self.unit(UnitKind::Module)? });
                } else if self.at("interface") && !self.word_k(1, "class") {
                    mods.push(Module { unit_pos: Some(unit_seen), ..self.unit(UnitKind::Interface)? });
                } else if self.at("package") {
                    // the compilation-unit items so far come before the package
                    // (one "$unit" module per run of items, in source order)
                    if !unit_items.is_empty() {
                        let items = std::mem::take(&mut unit_items);
                        mods.push(Module { kind: UnitKind::Package, name: "$unit".into(), params: vec![], ports: vec![], items, loc: l0, ts: self.ts_at(0), udp: None, pull: None, unit_pos: None });
                    }
                    let m = self.unit(UnitKind::Package)?;
                    // typedefs declared in a package are type names after pkg:: or import
                    mods.push(m);
                } else if self.at("primitive") {
                    mods.push(self.primitive()?);
                } else if self.at_config() {
                    mods.push(self.config_decl()?);
                } else if self.at("program") {
                    mods.push(Module { unit_pos: Some(unit_seen), ..self.unit(UnitKind::Program)? });
                } else {
                    let its = self.module_item()?;
                    static_lifetime_check(&its)?;
                    for it in &its {
                        match it {
                            Item::Decl(d) => drop(unit_names.insert(d.name.clone())),
                            Item::Param(p) => drop(unit_names.insert(p.name.clone())),
                            Item::Typedef(n, ..) => drop(unit_names.insert(n.clone())),
                            Item::Class(c) => drop(unit_names.insert(c.name.clone())),
                            Item::Func(f) => drop(unit_subs.insert(f.name.clone())),
                            _ => {}
                        }
                    }
                    unit_seen += its.len();
                    unit_items.extend(its);
                }
                Ok(())
            })();
            if let Err(e) = r {
                self.skip_unit(i0, e)?;
                continue;
            }
            if design_unit {
                for k in i0..self.i.saturating_sub(2) {
                    if matches!(&self.toks[k].t, Tok::Id(u) if u == "$unit") && matches!(&self.toks[k + 1].t, Tok::Op("::")) {
                        if let Tok::Id(n) = &self.toks[k + 2].t {
                            if !unit_names.contains(n) {
                                early_refs.push((n.clone(), Loc { line: self.toks[k].line, file: self.toks[k].file }));
                            }
                        }
                    }
                }
            }
        }
        if crate::diag::count() > 0 {
            // (the checks below would see an incomplete design)
            return self.err("");
        }
        // IEEE 1800-2017 3.12.1 / 26.3: a compilation-unit item must be
        // declared before `$unit::name` refers to it (subroutines excepted:
        // calls may precede the declaration)
        if let Some((n, l)) = early_refs.iter().find(|(n, _)| unit_names.contains(n) && !unit_subs.contains(n)) {
            return Err(ParseError { loc: *l, msg: format!("$unit::{} is referenced before its declaration", n) });
        }
        if !unit_items.is_empty() {
            mods.push(Module { kind: UnitKind::Package, name: "$unit".into(), params: vec![], ports: vec![], items: unit_items, loc: l0, ts: self.ts_at(0), udp: None, pull: None, unit_pos: None });
        }
        if let Some(e) = self.redecl.take() {
            return Err(e);
        }
        // a forward typedef is completed by a definition (IEEE 1800-2017 6.18)
        for (n, l) in &self.fwd_types {
            if !self.defined_types.contains(n) {
                return Err(ParseError { loc: *l, msg: format!("forward typedef {} has no definition", n) });
            }
        }
        Ok(mods)
    }
}

/// IEEE 1800-2017 6.21: variables declared in a design unit, package or
/// the compilation unit outside any procedural context are static; an
/// explicit `automatic` lifetime is not allowed there
fn static_lifetime_check(items: &[Item]) -> R<()> {
    for it in items {
        if let Item::Decl(d) = it {
            if d.automatic {
                return Err(ParseError { loc: d.loc, msg: format!("variable '{}' outside a procedural context cannot be automatic", d.name) });
            }
        }
    }
    Ok(())
}

/// a call of `randomize` (method, scope or std::)
/// arguments of a method call: omitted ones (`f(a, , c)`) are kept as
/// `Omitted` unless trailing (`f()`)
fn method_args(args: Vec<Option<Expr>>, l: Loc) -> Vec<Expr> {
    if args.len() == 1 && args[0].is_none() {
        return vec![];
    }
    args.into_iter().map(|a| a.unwrap_or_else(|| mk(ExprKind::Omitted, l))).collect()
}

/// the type named by a scope prefix expression
fn expr_as_type(e: ExprKind, l: Loc) -> DataType {
    let kind = match e {
        ExprKind::Id(n) => TypeKind::Named(None, n),
        ExprKind::Scoped(p, n) => TypeKind::Named(Some(p), n),
        ExprKind::TScoped(t, n) => TypeKind::Scoped(t, n),
        ExprKind::Type(t) => return *t,
        _ => TypeKind::Implicit,
    };
    DataType { kind, signed: None, packed: vec![], loc: l }
}

fn is_randomize_call(e: &Expr) -> bool {
    match &e.k {
        ExprKind::MethodCall(_, m, _) => m == "randomize",
        ExprKind::Call(f, _) => matches!(&f.k, ExprKind::Id(n) if n == "randomize") || matches!(&f.k, ExprKind::Scoped(p, n) if p == "std" && n == "randomize"),
        _ => false,
    }
}

// ---------------------------------------------------------------- classes and constraints
impl Parser {
    /// `#(args)` of a class specialization
    fn class_param_args(&mut self) -> R<Vec<(Option<String>, ParamArg)>> {
        self.expect("#")?;
        self.expect("(")?;
        let mut out = Vec::new();
        if self.accept(")") {
            return Ok(out);
        }
        loop {
            let mut name = None;
            let named = self.at(".") && self.is_id(1);
            if named {
                self.adv();
                name = Some(self.ident()?);
                self.expect("(")?;
            }
            let a = if self.at_virtual_if() || self.at_type_start() && !self.is_value_id() || self.kw_in(&["string", "real", "event"]) {
                let l = self.loc();
                match self.type_or_cast(l)? {
                    Expr { k: ExprKind::Type(dt), .. } => ParamArg::Type(*dt),
                    e => ParamArg::Val(e),
                }
            } else {
                ParamArg::Val(self.expr()?)
            };
            if named {
                self.expect(")")?;
            }
            out.push((name, a));
            if !self.accept(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(out)
    }

    /// `[virtual|interface] class name [#(params)] [extends base [#(...)] [(args)]]
    /// [implements I, ...]; items endclass`
    fn class_decl(&mut self) -> R<ClassDecl> {
        let l = self.loc();
        let is_virtual = self.word_k(0, "virtual");
        let is_iface = self.word_k(0, "interface");
        if is_virtual || is_iface {
            self.adv();
        }
        self.adv(); // class
        let over = self.override_specs()?;
        if over & !OVER_FINAL != 0 || over != 0 && is_iface {
            return self.err("a class may only be declared :final");
        }
        let name = self.ident()?;
        self.defined_types.insert(name.clone());
        self.typedefs.insert(name.clone());
        self.declare(&name, true);
        let outer_tparams = self.type_params.clone();
        let outer_class = self.cur_class.replace(name.clone());
        let outer_overs = std::mem::take(&mut self.overs);
        let r = self.scoped(|p| p.class_decl_rest(l, name.clone(), is_virtual, is_iface));
        self.cur_class = outer_class;
        let overs = std::mem::replace(&mut self.overs, outer_overs);
        let r = r.map(|mut c| {
            c.is_final = over != 0;
            c.overs = overs;
            c
        });
        let mine: HashSet<String> = self.type_params.difference(&outer_tparams).cloned().collect();
        self.class_tparams.insert(name, mine);
        self.type_params = outer_tparams;
        r
    }

    fn class_decl_rest(&mut self, l: Loc, name: String, is_virtual: bool, is_iface: bool) -> R<ClassDecl> {
        let mut params = Vec::new();
        if self.accept("#") {
            self.expect("(")?;
            let mut is_type = false;
            let mut dt: Option<DataType> = None;
            let mut local = false;
            while !self.at(")") {
                if self.at("localparam") || self.at("parameter") {
                    local = self.at("localparam");
                    self.adv();
                    is_type = self.accept_type_kw();
                    dt = if is_type { None } else { self.opt_dtype(false)? };
                } else if self.accept_type_kw() {
                    is_type = true;
                    dt = None;
                } else if !(self.is_id(0) && (self.at_k(1, "=") || self.at_k(1, ",") || self.at_k(1, ")"))) {
                    is_type = false;
                    dt = self.opt_dtype(false)?;
                }
                params.push(self.param_assign(dt.clone(), local, is_type)?);
                if !self.accept(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        let mut ext_args = None;
        let mut ifaces = Vec::new();
        let extends = if self.word_k(0, "extends") {
            self.adv();
            if is_iface {
                // an interface class extends any number of interface classes
                loop {
                    ifaces.push(self.data_type()?);
                    if !self.accept(",") {
                        break;
                    }
                }
                None
            } else {
                let dt = self.data_type()?;
                if self.accept("(") {
                    ext_args = Some(self.ctor_args()?);
                }
                // type parameters of the base class are visible here
                if let TypeKind::Named(_, b) | TypeKind::ClassSpec(_, b, _) = &dt.kind {
                    if let Some(t) = self.class_tparams.get(b) {
                        self.type_params.extend(t.iter().cloned());
                    }
                    // and so are its members (a property hides an outer type)
                    if let Some((_, names)) = self.class_scopes.get(b) {
                        let names = names.clone();
                        if let Some(sc) = self.scopes.last_mut() {
                            for (n, t) in names {
                                sc.entry(n).or_insert(t);
                            }
                        }
                    }
                }
                Some(dt)
            }
        } else {
            None
        };
        if self.word_k(0, "implements") {
            if is_iface {
                return self.err("an interface class cannot implement interface classes (use extends)");
            }
            self.adv();
            loop {
                ifaces.push(self.data_type()?);
                if !self.accept(",") {
                    break;
                }
            }
        }
        self.expect(";")?;
        let mut items = Vec::new();
        while !self.word_k(0, "endclass") {
            if matches!(self.tok(), Tok::Eof) {
                return self.err(if crate::diag::count() > 0 { "" } else { "missing endclass" });
            }
            let start = self.i;
            match self.class_item() {
                Ok(v) => items.extend(v),
                Err(_) if crate::diag::count() > 0 && self.i == start && self.past_class() => return self.err(""),
                Err(e) => self.recover(start, e, Level::Item)?,
            }
        }
        self.adv();
        self.end_label();
        if let Some(sc) = self.scopes.last() {
            let base = match &extends {
                Some(DataType { kind: TypeKind::Named(_, b) | TypeKind::ClassSpec(_, b, _), .. }) => Some(b.clone()),
                _ => None,
            };
            self.class_scopes.insert(name.clone(), (base, sc.clone()));
        }
        Ok(ClassDecl { name, params, extends, ext_args, ifaces, is_iface, is_virtual, is_final: false, overs: vec![], items, loc: l })
    }

    /// the arguments of a base class constructor: like those of a call, or
    /// `default`
    fn ctor_args(&mut self) -> R<Vec<Option<Expr>>> {
        if self.at("default") && self.at_k(1, ")") {
            let l = self.loc();
            self.i += 2;
            return Ok(vec![Some(mk(ExprKind::Id(DEFAULT_ARGS.into()), l))]);
        }
        self.call_args()
    }

    fn class_item(&mut self) -> R<Vec<ClassItem>> {
        if self.accept(";") {
            return Ok(vec![]);
        }
        if self.at("typedef") {
            return match self.typedef()? {
                Item::Typedef(n, dt, ud) => Ok(vec![ClassItem::Typedef(n, dt, ud)]),
                _ => Ok(vec![]),
            };
        }
        if self.at("parameter") || self.at("localparam") {
            let local = self.at("localparam");
            self.adv();
            let is_type = self.accept_type_kw();
            let dt = if is_type { None } else { self.opt_dtype(false)? };
            let mut out = vec![ClassItem::Param(self.param_assign(dt.clone(), local, is_type)?)];
            while self.accept(",") {
                out.push(ClassItem::Param(self.param_assign(dt.clone(), local, is_type)?));
            }
            self.expect(";")?;
            return Ok(out);
        }
        if self.word_k(0, "covergroup") {
            return match self.covergroup()? {
                Item::Covergroup(cg) => Ok(vec![ClassItem::Covergroup(cg)]),
                _ => Ok(vec![]),
            };
        }
        if self.word_k(0, "class") || (self.word_k(0, "virtual") || self.word_k(0, "interface")) && self.word_k(1, "class") {
            return Ok(vec![ClassItem::Class(std::rc::Rc::new(self.class_decl()?))]);
        }
        // qualifiers
        let (mut is_static, mut is_virtual, mut is_pure, mut is_extern, mut rand) = (false, false, false, false, 0u8);
        let mut vis = VIS_PUBLIC;
        let mut is_const = false;
        loop {
            if self.accept("const") {
                is_const = true;
            } else if self.accept("static") {
                is_static = true;
            } else if self.word_k(0, "virtual") && !self.at_virtual_if() {
                self.adv();
                is_virtual = true;
            } else if self.word_k(0, "pure") {
                self.adv();
                is_pure = true;
            } else if self.word_k(0, "extern") {
                self.adv();
                is_extern = true;
            } else if self.word_k(0, "local") && !self.at_k(1, "::") {
                self.adv();
                vis = VIS_LOCAL;
            } else if self.word_k(0, "protected") {
                self.adv();
                vis = VIS_PROTECTED;
            } else if self.word_k(0, "rand") {
                self.adv();
                rand = 1;
            } else if self.word_k(0, "randc") {
                self.adv();
                rand = 2;
            } else {
                break;
            }
        }
        if self.word_k(0, "constraint") {
            self.adv();
            let l = self.loc();
            let over = self.override_specs()?;
            let name = self.ident()?;
            if over != 0 {
                self.overs.push((name.clone(), true, over, l));
            }
            if self.accept(";") {
                let kind = if is_pure {
                    CONS_PURE
                } else if is_extern {
                    CONS_EXTERN
                } else {
                    CONS_IMPLICIT
                };
                return Ok(vec![ClassItem::ConsProto(name, is_static, kind, vis, l)]);
            }
            if is_pure || is_extern {
                return self.err(format!("{} constraint {} must not have a body", if is_pure { "pure" } else { "extern" }, name));
            }
            let items = self.cons_block()?;
            return Ok(vec![ClassItem::Constraint(name, items, is_static, vis)]);
        }
        if self.at("function") || self.at("task") {
            let proto = is_pure || is_extern;
            let f = self.func_p(proto)?;
            return Ok(vec![ClassItem::Method(f, is_virtual, is_pure, is_static, is_extern, vis)]);
        }
        let ds = self.decl()?;
        Ok(ds.into_iter().map(|mut d| {
            d.is_const |= is_const;
            ClassItem::Prop(d, is_static, rand, vis)
        }).collect())
    }

    /// out-of-class constraint block `[static] constraint C::name { ... }`
    fn extern_constraint(&mut self) -> R<Item> {
        let l = self.loc();
        let is_static = self.accept("static");
        self.adv(); // constraint
        let mut cls = self.ident()?;
        let outer_tparams = self.type_params.clone();
        if let Some(t) = self.class_tparams.get(&cls) {
            self.type_params.extend(t.iter().cloned());
        }
        self.expect("::")?;
        let mut name = self.ident()?;
        while self.accept("::") {
            cls = format!("{}::{}", cls, name);
            name = self.ident()?;
        }
        let items = self.cons_block();
        self.type_params = outer_tparams;
        let items = items?;
        // an optional `;` after the block
        let _ = self.accept(";");
        Ok(Item::ExternCons(cls, name, items, is_static, l))
    }

    /// `{ constraint items }`
    fn cons_block(&mut self) -> R<Vec<Cons>> {
        self.expect("{")?;
        let mut out = Vec::new();
        while !self.accept("}") {
            if matches!(self.tok(), Tok::Eof) {
                return self.err("unterminated constraint block");
            }
            out.extend(self.cons_item()?);
        }
        Ok(out)
    }

    /// a constraint item or a constraint set `{...}`
    fn cons_set(&mut self) -> R<Vec<Cons>> {
        if self.at("{") {
            self.cons_block()
        } else {
            self.cons_item()
        }
    }

    fn cons_item(&mut self) -> R<Vec<Cons>> {
        if self.accept(";") {
            return Ok(vec![]);
        }
        if self.at("if") {
            self.adv();
            self.expect("(")?;
            let c = self.expr()?;
            self.expect(")")?;
            let t = self.cons_set()?;
            let e = if self.accept("else") { self.cons_set()? } else { vec![] };
            return Ok(vec![Cons::If(c, t, e)]);
        }
        if self.at("foreach") {
            self.adv();
            self.expect("(")?;
            let al = self.loc();
            let mut arr = if self.word_k(0, "this") && self.at_k(1, ".") {
                self.adv();
                mk(ExprKind::Id("this".into()), al)
            } else {
                let n = self.ident()?;
                mk(ExprKind::Id(n), al)
            };
            if matches!(&arr.k, ExprKind::Id(n) if n == "this") {
                self.expect(".")?;
                let m = self.ident()?;
                arr = mk(ExprKind::Member(Box::new(arr), m), al);
            }
            while self.at(".") && self.is_id(1) {
                self.adv();
                let m = self.ident()?;
                arr = mk(ExprKind::Member(Box::new(arr), m), al);
            }
            self.expect("[")?;
            let mut vars = Vec::new();
            loop {
                if self.at(",") || self.at("]") {
                    vars.push(None);
                } else {
                    vars.push(Some(self.ident()?));
                }
                if !self.accept(",") {
                    break;
                }
            }
            self.expect("]")?;
            self.expect(")")?;
            let body = self.cons_set()?;
            return Ok(vec![Cons::Foreach(arr, vars, body)]);
        }
        if self.word_k(0, "solve") {
            self.adv();
            let mut a = vec![self.binary(1)?];
            while self.accept(",") {
                a.push(self.binary(1)?);
            }
            if !self.word_k(0, "before") {
                return self.err("expected 'before'");
            }
            self.adv();
            let mut b = vec![self.binary(1)?];
            while self.accept(",") {
                b.push(self.binary(1)?);
            }
            self.expect(";")?;
            return Ok(vec![Cons::Before(a, b)]);
        }
        if self.word_k(0, "soft") {
            self.adv();
            let e = self.binary(1)?;
            if self.word_k(0, "dist") {
                // a soft distribution is treated as a hard one
                let items = self.dist_items()?;
                self.expect(";")?;
                return Ok(vec![Cons::Dist(e, items)]);
            }
            self.expect(";")?;
            return Ok(vec![Cons::Soft(e)]);
        }
        if self.at("unique") && self.at_k(1, "{") {
            self.adv();
            self.expect("{")?;
            let mut items = vec![self.expr()?];
            while self.accept(",") {
                items.push(self.expr()?);
            }
            self.expect("}")?;
            self.expect(";")?;
            return Ok(vec![Cons::Unique(items)]);
        }
        if self.word_k(0, "disable") || self.at("disable") {
            // disable soft x;
            self.skip_to_semi()?;
            return Ok(vec![]);
        }
        let e = self.binary(1)?;
        if self.word_k(0, "dist") {
            let items = self.dist_items()?;
            self.expect(";")?;
            return Ok(vec![Cons::Dist(e, items)]);
        }
        if self.accept("->") {
            let body = self.cons_set()?;
            return Ok(vec![Cons::Impl(e, body)]);
        }
        self.expect(";")?;
        Ok(vec![Cons::Expr(e)])
    }

    /// `dist { item [:= w | :/ w], ... }`
    fn dist_items(&mut self) -> R<Vec<(Expr, Option<Expr>, bool)>> {
        self.adv(); // dist
        self.expect("{")?;
        let mut out = Vec::new();
        loop {
            if self.at("default") {
                // `default :/ w`: every value without an item of its own
                // (IEEE 1800-2023 18.5.3)
                let v = mk(ExprKind::Dollar, self.loc());
                self.adv();
                self.expect(":")?;
                self.expect("/")?;
                out.push((v, Some(self.expr()?), true));
                if !self.accept(",") {
                    break;
                }
                continue;
            }
            let v = self.range_or_expr()?;
            let (w, per_range) = if self.at(":") && self.at_k(1, "=") {
                self.i += 2;
                (Some(self.expr()?), false)
            } else if self.at(":") && self.at_k(1, "/") {
                self.i += 2;
                (Some(self.expr()?), true)
            } else {
                (None, false)
            };
            out.push((v, w, per_range));
            if !self.accept(",") {
                break;
            }
        }
        self.expect("}")?;
        Ok(out)
    }

    /// `with [(ids)] { constraints }` after a randomize call
    fn rand_with(&mut self, e: Expr) -> R<Expr> {
        if !is_randomize_call(&e) || !self.word_k(0, "with") {
            return Ok(e);
        }
        let l = self.loc();
        self.adv();
        let ids = if self.accept("(") {
            let mut v = Vec::new();
            while !self.at(")") {
                v.push(self.ident()?);
                if !self.accept(",") {
                    break;
                }
            }
            self.expect(")")?;
            Some(v)
        } else {
            None
        };
        let items = self.cons_block()?;
        Ok(mk(ExprKind::RandWith(Box::new(e), ids, items), l))
    }
}
