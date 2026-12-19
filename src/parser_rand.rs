//! `randcase` and `randsequence` (IEEE 1800-2017 18.16, 18.17).
//!
//! A child module of `parser`. Both statements are lowered to ordinary
//! statements while parsing:
//!
//! * `randcase` evaluates every weight once into a running sum and selects a
//!   branch with a 64-bit random number below the total (no branch when all
//!   weights are zero).
//! * `randsequence` expands its productions inline, starting from the top
//!   production: each production becomes a named block, a rule list with
//!   several alternatives a weighted choice like `randcase`, `if` / `case` /
//!   `repeat` production statements the corresponding statements, and
//!   `rand join` the productions in their written order (a legal
//!   interleaving). In code blocks `return` disables the block of the
//!   current production (assigning its value first) and `break` (outside a
//!   loop of the code block) the block of the whole randsequence. A
//!   production that returns a value is visible by its name, as a variable
//!   declared in the rule that uses it. Recursive productions are rejected.

use super::*;

/// a production `[type] name [(args)] : rule | rule ... ;`
struct Prod {
    /// None: void (no value)
    rtype: Option<DataType>,
    name: String,
    args: Vec<FuncArg>,
    rules: Vec<Rule>,
}

/// one alternative of a production
struct Rule {
    items: Vec<RsProd>,
    weight: Option<Expr>,
    /// code block after the weight
    code: Option<Stmt>,
    loc: Loc,
}

enum RsProd {
    /// production item: name, arguments
    Item(String, Vec<Option<Expr>>, Loc),
    Code(Stmt),
    If(Expr, Box<RsProd>, Option<Box<RsProd>>),
    Repeat(Expr, Box<RsProd>),
    Case(Expr, Vec<(Option<Vec<Expr>>, RsProd)>),
}

/// expansion context
struct Ctx<'a> {
    prods: &'a [Prod],
    /// name of the block of the whole randsequence (target of `break`)
    top: String,
    /// productions being expanded (recursion check)
    stack: Vec<usize>,
}

fn mkdt(base: &'static str, signed: bool, loc: Loc) -> DataType {
    DataType { kind: TypeKind::Base(base), signed: Some(signed), packed: vec![], loc }
}

fn var(name: &str, dt: DataType, loc: Loc) -> Decl {
    Decl {
        kind: DKind::Var,
        dt,
        name: name.to_string(),
        udims: vec![],
        init: None,
        loc,
        is_const: false,
        automatic: true,
        is_static: false,
        drive: Drive::default(),
    }
}

fn id(n: &str, l: Loc) -> Expr {
    mk(ExprKind::Id(n.to_string()), l)
}

fn st(s: StmtKind, loc: Loc) -> Stmt {
    Stmt { s, loc }
}

fn assign(lhs: Expr, rhs: Expr, l: Loc) -> Stmt {
    st(StmtKind::Assign(lhs, rhs, false, None), l)
}

/// the productions referenced (directly) by a rule item, with their locations
fn item_names<'a>(p: &'a RsProd, out: &mut Vec<&'a str>) {
    match p {
        RsProd::Item(n, _, _) => out.push(n),
        RsProd::Code(_) => {}
        RsProd::If(_, a, b) => {
            item_names(a, out);
            if let Some(b) = b {
                item_names(b, out);
            }
        }
        RsProd::Repeat(_, a) => item_names(a, out),
        RsProd::Case(_, items) => {
            for (_, a) in items {
                item_names(a, out);
            }
        }
    }
}

/// rewrite `return` / `break` of a code block: `ret` is the block of the
/// current production and its value variable, `top` the randsequence block
fn rewrite(s: Stmt, in_loop: bool, ret: &(String, Option<String>), top: &str) -> Stmt {
    let l = s.loc;
    let rw = |s: Stmt, lp: bool| rewrite(s, lp, ret, top);
    let rwb = |s: Box<Stmt>, lp: bool| Box::new(rewrite(*s, lp, ret, top));
    let k = match s.s {
        StmtKind::Return(e) => {
            let dis = st(StmtKind::Disable(ret.0.clone()), l);
            match (e, &ret.1) {
                (Some(e), Some(v)) => StmtKind::Block(None, vec![], vec![assign(id(v, l), e, l), dis]),
                _ => dis.s,
            }
        }
        StmtKind::Break if !in_loop => StmtKind::Disable(top.to_string()),
        StmtKind::Block(n, d, b) => StmtKind::Block(n, d, b.into_iter().map(|s| rw(s, in_loop)).collect()),
        StmtKind::If(c, t, e) => StmtKind::If(c, rwb(t, in_loop), e.map(|e| rwb(e, in_loop))),
        StmtKind::Case(k, e, items) => StmtKind::Case(k, e, items.into_iter().map(|(v, s)| (v, rw(s, in_loop))).collect()),
        StmtKind::For(i, c, step, b) => StmtKind::For(i, c, step, rwb(b, true)),
        StmtKind::Foreach(a, v, b) => StmtKind::Foreach(a, v, rwb(b, true)),
        StmtKind::While(c, b) => StmtKind::While(c, rwb(b, true)),
        StmtKind::DoWhile(b, c) => StmtKind::DoWhile(rwb(b, true), c),
        StmtKind::Repeat(c, b) => StmtKind::Repeat(c, rwb(b, true)),
        StmtKind::Forever(b) => StmtKind::Forever(rwb(b, true)),
        StmtKind::Timed(t, b) => StmtKind::Timed(t, rwb(b, in_loop)),
        StmtKind::Wait(c, b) => StmtKind::Wait(c, rwb(b, in_loop)),
        StmtKind::Qualified(q, b) => StmtKind::Qualified(q, rwb(b, in_loop)),
        StmtKind::Assert(c, p, f, k, lb) => StmtKind::Assert(c, p.map(|s| rwb(s, in_loop)), f.map(|s| rwb(s, in_loop)), k, lb),
        other => other,
    };
    st(k, l)
}

impl Parser {
    fn fresh(&mut self, what: &str) -> String {
        self.uniq += 1;
        format!("__{}{}", what, self.uniq)
    }

    /// select one of `bodies` with probability weight / sum of weights; each
    /// weight is evaluated once, nothing is executed when the sum is zero
    fn weighted_choice(&mut self, weights: Vec<Expr>, mut bodies: Vec<Stmt>, l: Loc) -> Stmt {
        if bodies.len() == 1 && weights.is_empty() {
            return bodies.pop().unwrap();
        }
        let pre = self.fresh("rw");
        let u64t = || mkdt("longint", false, l);
        let num = |v: &str| mk(ExprKind::Num(parse_number(l, v).unwrap()), l);
        let mut decls = Vec::new();
        let mut stmts = Vec::new();
        let n = bodies.len();
        // running sums c0 = w0, c1 = c0 + w1, ...
        for (k, w) in weights.into_iter().enumerate() {
            let c = format!("{}_c{}", pre, k);
            decls.push(var(&c, u64t(), l));
            let w = mk(ExprKind::Cast(Box::new(Cast::Type(u64t())), Box::new(w)), l);
            let v = if k == 0 { w } else { mk(ExprKind::Binop("+", Box::new(id(&format!("{}_c{}", pre, k - 1), l)), Box::new(w)), l) };
            stmts.push(assign(id(&c, l), v, l));
        }
        let r = format!("{}_r", pre);
        decls.push(var(&r, u64t(), l));
        let total = id(&format!("{}_c{}", pre, n - 1), l);
        let rnd = mk(ExprKind::Concat(vec![mk(ExprKind::SysCall("$urandom".into(), vec![]), l), mk(ExprKind::SysCall("$urandom".into(), vec![]), l)]), l);
        let pick = assign(id(&r, l), mk(ExprKind::Binop("%", Box::new(rnd), Box::new(total.clone())), l), l);
        // if (r < c0) b0 else if (r < c1) b1 ...
        let mut chain: Option<Stmt> = None;
        for k in (0..n).rev() {
            let body = bodies.pop().unwrap();
            chain = Some(match chain {
                None => body,
                Some(rest) => {
                    let c = mk(ExprKind::Binop("<", Box::new(id(&r, l)), Box::new(id(&format!("{}_c{}", pre, k), l))), l);
                    st(StmtKind::If(c, Box::new(body), Some(Box::new(rest))), l)
                }
            });
        }
        let nz = mk(ExprKind::Binop("!=", Box::new(total), Box::new(num("0"))), l);
        stmts.push(st(StmtKind::If(nz, Box::new(st(StmtKind::Block(None, vec![], vec![pick, chain.unwrap()]), l)), None), l));
        st(StmtKind::Block(None, decls, stmts), l)
    }

    /// `randcase weight : stmt ... endcase` (after the keyword)
    pub(super) fn randcase(&mut self, l: Loc) -> R<Stmt> {
        let mut weights = Vec::new();
        let mut bodies = Vec::new();
        while !self.accept("endcase") {
            if matches!(self.tok(), Tok::Eof) {
                return self.err("expected 'endcase'");
            }
            weights.push(self.expr()?);
            self.expect(":")?;
            bodies.push(self.stmt_or_null()?);
        }
        if bodies.is_empty() {
            return self.err("randcase without items");
        }
        Ok(self.weighted_choice(weights, bodies, l))
    }

    /// `randsequence ( [name] ) productions endsequence` (after the keyword)
    pub(super) fn randsequence(&mut self, l: Loc) -> R<Stmt> {
        self.expect("(")?;
        let start = if self.is_id(0) { Some(self.ident()?) } else { None };
        self.expect(")")?;
        let mut prods = Vec::new();
        while !self.word_k(0, "endsequence") {
            if matches!(self.tok(), Tok::Eof) {
                return self.err("expected 'endsequence'");
            }
            let p = self.rs_production()?;
            if prods.iter().any(|q: &Prod| q.name == p.name) {
                return self.err(format!("production '{}' is defined twice", p.name));
            }
            prods.push(p);
        }
        self.adv();
        if prods.is_empty() {
            return self.err("randsequence without productions");
        }
        let start = start.unwrap_or_else(|| prods[0].name.clone());
        let top = self.fresh("rs");
        let mut cx = Ctx { prods: &prods, top: top.clone(), stack: vec![] };
        let mut decls = Vec::new();
        if let Some(p) = prods.iter().find(|p| p.name == start) {
            if let Some(dt) = &p.rtype {
                decls.push(var(&p.name, dt.clone(), l));
            }
        }
        let body = self.rs_expand(&mut cx, &start, &[], l)?;
        Ok(st(StmtKind::Block(Some(top), decls, vec![body]), l))
    }

    fn rs_production(&mut self) -> R<Prod> {
        let l = self.loc();
        let rtype = if self.accept("void") {
            None
        } else if self.is_id(0) && (self.at_k(1, ":") || self.at_k(1, "(")) {
            None
        } else {
            self.opt_dtype(false)?
        };
        let name = self.ident()?;
        let mut args = Vec::new();
        if self.accept("(") {
            let mut d = "input";
            let mut dt = DataType { kind: TypeKind::Base("logic"), signed: None, packed: vec![], loc: l };
            while !self.at(")") {
                if let Tok::Kw(k @ ("input" | "output" | "inout" | "ref")) = self.tok().clone() {
                    self.adv();
                    d = k;
                }
                if !(self.is_id(0) && (self.at_k(1, ",") || self.at_k(1, ")") || self.at_k(1, "=") || self.at_k(1, "["))) {
                    if let Some(t) = self.opt_dtype(false)? {
                        dt = t;
                    }
                }
                let n = self.ident()?;
                let udims = self.udims()?;
                let default = if self.accept("=") { Some(self.expr()?) } else { None };
                args.push(FuncArg { dir: d, refk: 0, dt: dt.clone(), name: n, udims, default });
                if !self.accept(",") {
                    break;
                }
            }
            self.expect(")")?;
            if let Some(a) = args.iter().find(|a| a.dir != "input") {
                return self.err(format!("production argument '{}': only input arguments are supported", a.name));
            }
        }
        self.expect(":")?;
        let mut rules = vec![self.rs_rule()?];
        while self.accept("|") {
            rules.push(self.rs_rule()?);
        }
        self.expect(";")?;
        let _ = l;
        Ok(Prod { rtype, name, args, rules })
    }

    fn rs_rule(&mut self) -> R<Rule> {
        let l = self.loc();
        let mut items = Vec::new();
        if self.word_k(0, "rand") && self.at_k(1, "join") {
            self.i += 2;
            if self.accept("(") {
                // the interleaving bias does not matter for a sequential order
                self.expr()?;
                self.expect(")")?;
            }
            while self.is_id(0) {
                items.push(self.rs_item()?);
            }
            if items.len() < 2 {
                return self.err("rand join needs at least two productions");
            }
        } else {
            loop {
                if self.at("{") {
                    items.push(RsProd::Code(self.rs_code()?));
                } else if self.at("if") {
                    self.adv();
                    self.expect("(")?;
                    let c = self.expr()?;
                    self.expect(")")?;
                    let t = self.rs_item()?;
                    let e = if self.accept("else") { Some(Box::new(self.rs_item()?)) } else { None };
                    items.push(RsProd::If(c, Box::new(t), e));
                } else if self.at("repeat") {
                    self.adv();
                    self.expect("(")?;
                    let c = self.expr()?;
                    self.expect(")")?;
                    items.push(RsProd::Repeat(c, Box::new(self.rs_item()?)));
                } else if self.at("case") {
                    self.adv();
                    self.expect("(")?;
                    let e = self.expr()?;
                    self.expect(")")?;
                    let mut cases = Vec::new();
                    while !self.accept("endcase") {
                        if matches!(self.tok(), Tok::Eof) {
                            return self.err("expected 'endcase'");
                        }
                        let vals = if self.accept("default") {
                            let _ = self.accept(":");
                            None
                        } else {
                            let mut v = vec![self.expr()?];
                            while self.accept(",") {
                                v.push(self.expr()?);
                            }
                            self.expect(":")?;
                            Some(v)
                        };
                        let it = self.rs_item()?;
                        self.expect(";")?;
                        cases.push((vals, it));
                    }
                    items.push(RsProd::Case(e, cases));
                } else if self.is_id(0) {
                    items.push(self.rs_item()?);
                } else {
                    break;
                }
            }
        }
        let mut weight = None;
        let mut code = None;
        if self.at(":") && self.at_k(1, "=") {
            self.i += 2;
            weight = Some(if self.accept("(") {
                let e = self.expr()?;
                self.expect(")")?;
                e
            } else {
                self.primary()?
            });
            if self.at("{") {
                code = Some(self.rs_code()?);
            }
        }
        Ok(Rule { items, weight, code, loc: l })
    }

    /// production_item: `name [(args)]`
    fn rs_item(&mut self) -> R<RsProd> {
        let l = self.loc();
        let n = self.ident()?;
        let args = if self.accept("(") { self.call_args()? } else { vec![] };
        Ok(RsProd::Item(n, args, l))
    }

    /// `{ declarations statements }`
    fn rs_code(&mut self) -> R<Stmt> {
        let l = self.loc();
        self.expect("{")?;
        let mut decls = Vec::new();
        let mut stmts = Vec::new();
        while !self.accept("}") {
            if matches!(self.tok(), Tok::Eof) {
                return self.err("expected '}'");
            }
            if self.is_decl_start() && stmts.is_empty() {
                decls.extend(self.decl()?);
            } else {
                stmts.push(self.stmt()?);
            }
        }
        Ok(st(StmtKind::Block(None, decls, stmts), l))
    }

    /// the statement of one use of production `name`
    fn rs_expand(&mut self, cx: &mut Ctx, name: &str, actuals: &[Option<Expr>], l: Loc) -> R<Stmt> {
        let Some(pi) = cx.prods.iter().position(|p| p.name == name) else {
            return Err(ParseError { loc: l, msg: format!("undefined production '{}'", name) });
        };
        if cx.stack.contains(&pi) {
            return Err(ParseError { loc: l, msg: format!("recursive production '{}' is not supported", name) });
        }
        let p = &cx.prods[pi];
        if actuals.len() > p.args.len() {
            return Err(ParseError { loc: l, msg: format!("too many arguments for production '{}'", name) });
        }
        cx.stack.push(pi);
        let blk = self.fresh(&format!("rsp_{}_", name));
        let ret = (blk.clone(), p.rtype.as_ref().map(|_| p.name.clone()));
        let mut bodies = Vec::new();
        let mut weights = Vec::new();
        let weighted = p.rules.len() > 1;
        for r in &p.rules {
            bodies.push(self.rs_rule_stmt(cx, r, &ret)?);
            if weighted {
                weights.push(r.weight.clone().unwrap_or_else(|| mk(ExprKind::Num(parse_number(r.loc, "1").unwrap()), r.loc)));
            } else if let Some(w) = &r.weight {
                // a single alternative is taken when its weight is not zero
                weights.push(w.clone());
            }
        }
        cx.stack.pop();
        let body = self.weighted_choice(weights, bodies, l);
        // arguments: evaluated in the caller's scope into temporaries, then
        // copied into the formals of the production block
        let mut outer_d = Vec::new();
        let mut outer_s = Vec::new();
        let mut inner_d = Vec::new();
        let mut inner_s = Vec::new();
        for (k, a) in p.args.iter().enumerate() {
            let v = match actuals.get(k).cloned().flatten().or_else(|| a.default.clone()) {
                Some(v) => v,
                None => return Err(ParseError { loc: l, msg: format!("missing argument '{}' of production '{}'", a.name, name) }),
            };
            let t = format!("{}_a{}", blk, k);
            let mut d = var(&t, a.dt.clone(), l);
            d.udims = a.udims.clone();
            outer_d.push(d);
            outer_s.push(assign(id(&t, l), v, l));
            let mut d = var(&a.name, a.dt.clone(), l);
            d.udims = a.udims.clone();
            inner_d.push(d);
            inner_s.push(assign(id(&a.name, l), id(&t, l), l));
        }
        inner_s.push(body);
        let inner = st(StmtKind::Block(Some(blk), inner_d, inner_s), l);
        if outer_d.is_empty() {
            return Ok(inner);
        }
        outer_s.push(inner);
        Ok(st(StmtKind::Block(None, outer_d, outer_s), l))
    }

    /// the statements of one rule; `ret`: block and value variable of the production
    fn rs_rule_stmt(&mut self, cx: &mut Ctx, r: &Rule, ret: &(String, Option<String>)) -> R<Stmt> {
        let l = r.loc;
        // variables holding the values of the productions this rule uses
        let mut names = Vec::new();
        for it in &r.items {
            item_names(it, &mut names);
        }
        let mut decls: Vec<Decl> = Vec::new();
        for n in names {
            if let Some(p) = cx.prods.iter().find(|p| p.name == n) {
                if let (Some(dt), false) = (&p.rtype, decls.iter().any(|d| d.name == n)) {
                    decls.push(var(n, dt.clone(), l));
                }
            }
        }
        let mut stmts = Vec::new();
        for it in &r.items {
            stmts.push(self.rs_prod_stmt(cx, it, ret)?);
        }
        if let Some(c) = &r.code {
            stmts.push(rewrite(c.clone(), false, ret, &cx.top));
        }
        Ok(st(StmtKind::Block(None, decls, stmts), l))
    }

    fn rs_prod_stmt(&mut self, cx: &mut Ctx, it: &RsProd, ret: &(String, Option<String>)) -> R<Stmt> {
        Ok(match it {
            RsProd::Item(n, a, l) => self.rs_expand(cx, n, a, *l)?,
            RsProd::Code(s) => rewrite(s.clone(), false, ret, &cx.top),
            RsProd::If(c, t, e) => {
                let t = self.rs_prod_stmt(cx, t, ret)?;
                let e = match e {
                    Some(e) => Some(Box::new(self.rs_prod_stmt(cx, e, ret)?)),
                    None => None,
                };
                st(StmtKind::If(c.clone(), Box::new(t), e), c.loc)
            }
            RsProd::Repeat(c, b) => {
                let b = self.rs_prod_stmt(cx, b, ret)?;
                st(StmtKind::Repeat(c.clone(), Box::new(b)), c.loc)
            }
            RsProd::Case(e, items) => {
                let mut out = Vec::new();
                for (v, b) in items {
                    out.push((v.clone(), self.rs_prod_stmt(cx, b, ret)?));
                }
                st(StmtKind::Case(CaseKind::Case, e.clone(), out), e.loc)
            }
        })
    }
}
