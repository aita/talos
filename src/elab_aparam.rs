//! Unpacked array parameters of modules and interfaces (a child module of
//! `elab`): `parameter cfg_t Rst[N] = pkg::RstDefault` in a parameter port
//! list, overridden by `#(.Rst(Other))` or a pattern (IEEE 1800-2017 6.20.1,
//! 23.10). Such a parameter is a read-only array variable initialized
//! with constant elements, as an array parameter of a module body is; an
//! override is evaluated in the scope of the instantiating module.

use super::*;

impl Elab {
    /// whether parameter `n` (named, or the `pos`-th overridable one) of
    /// module `mname` is an unpacked array value parameter
    pub(super) fn is_array_param(&self, mname: &str, n: &Option<String>, pos: usize) -> bool {
        let Some(m) = self.modules.get(mname) else { return false };
        let p = match n {
            Some(n) => m.params.iter().find(|p| p.name == *n),
            None => m.params.iter().filter(|p| !p.local).nth(pos),
        };
        p.is_some_and(|p| !p.udims.is_empty() && !p.is_type)
    }

    /// declare the unpacked array parameter `p` of the module elaborated in
    /// `sc`, with the value of its override `ov` or its default
    pub(super) fn array_param(&mut self, sc: &ScopeRef, p: &ast::Param, ov: Option<&OverrideVal>) -> R<()> {
        let (vsc, e) = match ov {
            Some(OverrideVal::Arr(e, psc)) => (psc.clone(), e.clone()),
            Some(_) => return err(p.loc, format!("array parameter {} given a value that is not an unpacked array", p.name)),
            None => match &p.val {
                Some(e) => (sc.clone(), e.clone()),
                None => return err(p.loc, format!("parameter {} has no value", p.name)),
            },
        };
        let dt = p.dt.clone().unwrap_or(ast::DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: p.loc });
        let d = ast::Decl { kind: DKind::Var, dt, name: p.name.clone(), udims: p.udims.clone(), init: None, loc: p.loc, is_const: true, automatic: false, is_static: false, drive: Default::default() };
        let v = self.declare_local(sc, &d)?;
        let s = match self.array_assign(&vsc, v, &e, false)? {
            Some(s) => s,
            None => return err(e.loc, format!("the value of array parameter {} is not an unpacked array", p.name)),
        };
        let mut vals = Vec::new();
        if let Stmt::Block(_, l) = &s {
            for x in l {
                if let Stmt::Assign(_, r) = x {
                    match self.eval_const(r) {
                        Ok(c) => vals.push(c),
                        Err(_) => return err(e.loc, format!("the value of parameter {} is not constant", p.name)),
                    }
                }
            }
        }
        let var = &self.d.vars[v as usize];
        let mut by_off = vec![var.init.clone(); vals.len()];
        for (k, x) in vals.into_iter().enumerate() {
            if let Some(slot) = by_off.get_mut(crate::eval::decl_off(var, k)) {
                *slot = x;
            }
        }
        self.d.vars[v as usize].arr_init = Some(by_off);
        Ok(())
    }
}
