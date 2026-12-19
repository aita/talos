//! Declaration order in the compilation unit (a child module of `elab`).
//! A data object declared in `$unit` after a design element in the source
//! is not visible in it by a simple name (IEEE 1800-2017 3.12.1: the
//! compilation-unit scope is built in source order, and names are declared
//! before use, 6.18 / 23.9); such a reference is an upward hierarchical
//! name instead (23.8). Types, classes and subroutines are not hidden.

use super::*;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct UnitOrder {
    /// the data objects (variables, nets, parameters) of the compilation
    /// unit with the index of their item, in source order
    values: Vec<(usize, String)>,
    /// the hidden names of each design element, by its unit position
    cache: HashMap<usize, Option<Rc<HashSet<String>>>>,
}

impl Elab {
    /// collect the compilation unit's data objects in source order
    pub(super) fn unit_order_init(&mut self, mods: &[Module]) {
        let mut k = 0;
        for m in mods.iter().filter(|m| m.name == "$unit") {
            for it in &m.items {
                match it {
                    Item::Decl(d) => self.unit_order.values.push((k, d.name.clone())),
                    Item::Param(p) if !p.is_type => self.unit_order.values.push((k, p.name.clone())),
                    _ => {}
                }
                k += 1;
            }
        }
    }

    /// the compilation-unit data objects declared after design element `m`
    /// (None if there are none; with --relaxed-declaration-order every
    /// name is visible)
    pub(super) fn unit_hidden(&mut self, m: &Module) -> Option<Rc<HashSet<String>>> {
        let pos = m.unit_pos?;
        if self.relaxed_order {
            return None;
        }
        if let Some(h) = self.unit_order.cache.get(&pos) {
            return h.clone();
        }
        let before: HashSet<&str> = self.unit_order.values.iter().filter(|(k, _)| *k < pos).map(|(_, n)| n.as_str()).collect();
        let later: HashSet<String> = self.unit_order.values.iter().filter(|(k, n)| *k >= pos && !before.contains(n.as_str())).map(|(_, n)| n.clone()).collect();
        let h = if later.is_empty() { None } else { Some(Rc::new(later)) };
        self.unit_order.cache.insert(pos, h.clone());
        h
    }
}

impl Elab {
    /// an instance named `n` in an instance enclosing the instance of
    /// `sc`, or an enclosing instance of module `n`, nearest first: the
    /// first name of an upward hierarchical reference `n.x` (IEEE 1800-2017
    /// 23.8), searched after the lexical scopes
    pub(super) fn upward_scope(&self, sc: &ScopeRef, n: &str) -> Option<ScopeRef> {
        let mut root = sc.clone();
        loop {
            let p = root.borrow().parent.clone();
            match p {
                Some(p) => root = p,
                None => break,
            }
        }
        let mut path = root.borrow().path.clone();
        loop {
            // the module name of an enclosing instance names that instance
            if self.inst_defs.get(&path).is_some_and(|d| d == n) {
                if let Some(s) = self.path_scopes.get(&path) {
                    return Some(s.clone());
                }
            }
            // drop the last path component (an instance name, maybe indexed)
            let mut depth = 0;
            let mut cut = None;
            for (k, c) in path.char_indices().rev() {
                match c {
                    ']' => depth += 1,
                    '[' => depth -= 1,
                    '.' if depth == 0 => {
                        cut = Some(k);
                        break;
                    }
                    _ => {}
                }
            }
            path.truncate(cut?);
            if let Some(Sym::Scope(s)) = self.path_scopes.get(&path).and_then(|p| p.borrow().tbl.get(n).cloned()) {
                return Some(s);
            }
        }
    }
}

impl Elab {
    /// With --relaxed-declaration-order (iverilog's
    /// -gno-strict-parameter-declaration), a parameter of a scope may name
    /// a declaration made after it in the same scope (an enum constant,
    /// another parameter). Those whose value could not be computed in
    /// source order are retried once all other declarations of the scope
    /// exist, as long as that makes progress; the first one still failing
    /// reports its error.
    pub(super) fn late_params(&mut self, sc: &ScopeRef, mut late: Vec<&ast::Param>, ov: &HashMap<String, OverrideVal>) -> R<()> {
        while !late.is_empty() {
            let before = late.len();
            let mut rest = Vec::new();
            let mut first_err = None;
            for p in std::mem::take(&mut late) {
                let dp = self.defparam_for(sc, p)?;
                match self.param_value(sc, p, dp.as_ref().or(ov.get(&p.name))) {
                    Ok(s) => self.declare(sc, &p.name, s, p.loc)?,
                    Err(e) => {
                        first_err.get_or_insert(e);
                        rest.push(p);
                    }
                }
            }
            if rest.len() == before {
                if let Some(e) = first_err {
                    return Err(e);
                }
            }
            late = rest;
        }
        Ok(())
    }
}

impl Elab {
    /// a port declaration naming a parameter of the module declared later
    /// (a localparam of the body in the type of an ANSI port, say): with
    /// the strict declaration order this is a use before the declaration
    /// (IEEE 1800-2017 6.18, 23.9), which --relaxed-declaration-order allows
    /// (as iverilog and Verilator do)
    pub(super) fn port_order_err(&self, items: &[Item], e: ElabError) -> ElabError {
        for it in items {
            if let Item::Param(p) = it {
                if e.msg == format!("undeclared identifier {}", p.name) {
                    return ElabError { loc: e.loc, msg: format!("{} is used before its declaration (--relaxed-declaration-order allows it)", p.name) };
                }
            }
        }
        e
    }
}

impl Elab {
    /// the item index of the declaration of `n` in scope `sc`: references in
    /// earlier items do not see it (IEEE 1800-2017 23.9), unless the
    /// declaration order is relaxed
    pub(super) fn note_decl_pos(&mut self, sc: &ScopeRef, n: &str, pos: usize) {
        if !self.relaxed_order {
            sc.borrow_mut().decl_pos.insert(n.to_string(), pos);
        }
    }

    /// With a relaxed declaration order, a plain type name that the parser
    /// read as a type in a context that also takes an expression (`$bits`)
    /// names a value if the nearest declaration of the name in any order is
    /// one (a variable declared later in the same scope hides an outer type)
    pub(super) fn relaxed_value(&self, sc: &ScopeRef, x: &ast::Expr) -> Option<ast::Expr> {
        let AK::Type(dt) = &x.k else { return None };
        match &dt.kind {
            TypeKind::Named(None, n) if self.relaxed_order && dt.packed.is_empty() && matches!(lookup_by_ord(sc, n, &|_| true, false), Some(Sym::Var(_))) => Some(ast::mk(AK::Id(n.clone()), x.loc)),
            _ => None,
        }
    }
}

/// whether expression `e` names an instance declared in `items` (by its
/// simple name)
pub(super) fn names_instance(items: &[Item], e: &ast::Expr) -> bool {
    let mut found = false;
    crate::check::visit_expr(e, &mut |x| {
        if let AK::Id(n) = &x.k {
            found |= items.iter().any(|i| matches!(i, Item::Inst(ins) if ins.iname == *n));
        }
    });
    found
}
