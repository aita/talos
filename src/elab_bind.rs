//! Bind directives (a child module of `elab`, IEEE 1800-2017 23.11):
//! `bind target [: inst, ...] instantiation;` adds the instantiation to
//! every instance of module `target`, to the listed instances of it, or to
//! the instance named by the path `target`. A bound instance is elaborated
//! as an item of the target scope (its port connections and parameters
//! name things there), after the target's own items.

use super::*;

impl Elab {
    /// record the bind directives among `items`, written in the scope with
    /// path `base` (None: the compilation unit; instance paths are then
    /// absolute)
    pub(super) fn register_binds(&mut self, base: Option<&str>, items: &[Item]) {
        for it in items {
            let Item::Bind(target, only, insts, _) = it else { continue };
            if only.is_empty() && self.modules.contains_key(target) {
                self.bind_mods.entry(target.clone()).or_default().extend(insts.iter().cloned());
                continue;
            }
            let paths = if only.is_empty() { std::slice::from_ref(target) } else { &only[..] };
            for p in paths {
                let first = p.split(['.', '[']).next().unwrap_or("");
                let abs = match base {
                    Some(b) if !self.tops.contains_key(first) => format!("{}.{}", b, p),
                    _ => p.clone(),
                };
                self.bind_paths.entry(abs).or_default().extend(insts.iter().cloned());
            }
        }
    }

    /// the instances bound into the scope with path `path`, an instance of
    /// module `mname`
    pub(super) fn bound_insts(&mut self, mname: &str, path: &str) -> Vec<Item> {
        let mut out: Vec<Item> = self.bind_mods.get(mname).map(|v| v.clone()).unwrap_or_default();
        if let Some(v) = self.bind_paths.remove(path) {
            out.extend(v);
        }
        out
    }

    /// check that every bind directive naming an instance path found it
    pub(super) fn binds_done(&self) -> R<()> {
        match self.bind_paths.iter().min_by(|a, b| a.0.cmp(b.0)) {
            Some((p, v)) => err(v.first().map(|i| match i { Item::Inst(i) => i.loc, Item::CheckerInst(c) => c.loc, _ => Loc::default() }).unwrap_or_default(), format!("bind target {} is not an instance", p)),
            None => Ok(()),
        }
    }
}
