//! Libraries and configurations (a child module of `elab`, IEEE 1800-2017
//! §33): which cell an instance is bound to.
//!
//! `Elab::modules` has the cells an instance gets without a configuration,
//! by name; the cells of every library are there too, as `library.cell`. A
//! configuration changes the name an instance looks its module up with.

use super::*;
use ast::{ConfigAct, ConfigDecl, ConfigTarget};
use std::collections::HashSet;

/// a configuration in effect below one instance
struct Active {
    /// path of the instance of its design cell, and the name of that cell
    root: String,
    cell: String,
    cfg: Rc<ConfigDecl>,
    /// the scope of its local parameters
    scope: ScopeRef,
    lib: String,
}

#[derive(Default)]
pub struct Libs {
    /// the library of every source file (empty: no library map)
    pub files: Vec<String>,
    /// the libraries, in the order they are searched in
    pub order: Vec<String>,
    pub configs: Vec<Rc<ConfigDecl>>,
    active: Vec<Active>,
    /// the library of the cell of an instance, by path
    of_inst: HashMap<String, String>,
    /// the liblist an instance clause gives an instance and those below it
    lists: HashMap<String, Vec<String>>,
    /// clauses that applied: configuration, clause
    used: HashSet<(String, usize)>,
}

/// what an instance is bound to
pub(super) struct Bound {
    /// key of `Elab::modules`
    pub key: String,
    /// parameter values of a `use` clause (empty: the defaults of the cell)
    pub params: Option<Vec<(String, Option<OverrideVal>)>>,
}

/// the entry of the innermost instance `path` is in
fn enclosing<'a, T>(m: &'a HashMap<String, T>, path: &str) -> Option<&'a T> {
    let mut p = path;
    loop {
        if let Some(x) = m.get(p) {
            return Some(x);
        }
        p = &p[..p.rfind('.')?];
    }
}

fn cell_key(lib: &str, cell: &str) -> String {
    format!("{}.{}", lib, cell)
}

/// a path without the indices of instance arrays at its end
fn unindexed(p: &str) -> &str {
    p.strip_suffix(']').and_then(|x| x.rfind('[')).map_or(p, |k| &p[..k])
}

impl Elab {
    fn lib_of_file(&self, l: Loc) -> String {
        self.libs.files.get(l.file as usize).cloned().unwrap_or_else(|| crate::libmap::WORK.to_string())
    }

    /// the cells of the design, by library. Without a configuration the
    /// libraries are searched in the order of the library map.
    pub(super) fn register_cells(&mut self, mods: &[Module]) {
        if self.libs.files.is_empty() && self.libs.configs.is_empty() {
            return;
        }
        if self.libs.order.is_empty() {
            self.libs.order.push(crate::libmap::WORK.into());
        }
        let is_lib = |el: &Elab, m: &Module| el.lib_files.contains(&(m.loc.file as usize));
        for m in mods.iter().filter(|m| m.kind != UnitKind::Package) {
            let key = cell_key(&self.lib_of_file(m.loc), &m.name);
            // a source-file module takes precedence over a -v / -y one
            if !is_lib(self, m) || !self.modules.contains_key(&key) {
                self.modules.insert(key, Rc::new(m.clone()));
            }
        }
        for m in mods.iter().filter(|m| m.kind != UnitKind::Package) {
            if let Some(x) = self.libs.order.iter().find_map(|l| self.modules.get(&cell_key(l, &m.name))) {
                self.modules.insert(m.name.clone(), x.clone());
            }
        }
    }

    /// is `m` the module of its name an instance gets without a configuration?
    pub(super) fn is_default_cell(&self, m: &Module) -> bool {
        self.libs.files.is_empty() || self.modules.get(&m.name).is_some_and(|x| x.loc == m.loc)
    }

    /// the library and name of a cell of the design, for messages and `%l`
    pub(super) fn library_of(&self, m: &Module) -> String {
        self.lib_of_file(m.loc)
    }

    /// the top-level modules `names` (of --top) name: cells, or the design
    /// cells of configurations
    pub(super) fn named_tops(&mut self, names: &str) -> R<Vec<Rc<Module>>> {
        let mut v = Vec::new();
        for n in names.split(',') {
            let cfg = n.strip_suffix(":config").unwrap_or(n);
            let c = self.libs.configs.iter().find(|c| c.name == cfg).cloned();
            match (self.modules.get(n), c) {
                (Some(m), _) => {
                    self.libs.of_inst.insert(m.name.clone(), self.lib_of_file(m.loc));
                    v.push(m.clone());
                }
                (None, Some(c)) => {
                    for d in &c.design {
                        let m = self.config_root(&c, d, None)?;
                        if v.iter().any(|x: &Rc<Module>| x.name == m.name) {
                            return err(c.loc, format!("{} is a top-level module twice", m.name));
                        }
                        v.push(m);
                    }
                }
                _ => return err(Loc::default(), format!("no module {}", n)),
            }
        }
        Ok(v)
    }

    /// put configuration `c` in effect for its design cell `d`, the instance
    /// with path `at` (None: a top-level module)
    fn config_root(&mut self, c: &Rc<ConfigDecl>, d: &(Option<String>, String), at: Option<&str>) -> R<Rc<Module>> {
        let own = self.lib_of_file(c.loc);
        let lib = d.0.clone().unwrap_or_else(|| own.clone());
        let Some(m) = self.modules.get(&cell_key(&lib, &d.1)).cloned() else {
            return err(c.loc, format!("config {}: no cell {} in library {}", c.name, d.1, lib));
        };
        let root = at.unwrap_or(&d.1).to_string();
        let scope = new_scope(self.unit.clone().as_ref(), &c.name);
        for p in &c.params {
            let s = self.param_value(&scope, p, None)?;
            self.declare(&scope, &p.name, s, p.loc)?;
        }
        for r in &c.rules {
            if let ConfigTarget::Inst(p) = &r.target {
                if !c.design.iter().any(|d| d.1 == unindexed(&p[0])) {
                    return err(r.loc, format!("config {}: {} is not below a cell of the design statement", c.name, r.target));
                }
            }
            let libs = match &r.act {
                ConfigAct::Liblist(l) => l.clone(),
                ConfigAct::Use { cell: Some((Some(l), _)), .. } => vec![l.clone()],
                _ => vec![],
            };
            self.known_libs(&libs, c, r.loc)?;
        }
        self.known_libs(c.default.as_deref().unwrap_or(&[]), c, c.loc)?;
        self.libs.of_inst.insert(root.clone(), lib.clone());
        self.libs.active.push(Active { root, cell: d.1.clone(), cfg: c.clone(), scope, lib: own });
        Ok(m)
    }

    fn known_libs(&self, l: &[String], c: &ConfigDecl, at: Loc) -> R<()> {
        match l.iter().find(|x| !self.libs.order.contains(x)) {
            Some(x) => err(at, format!("config {}: unknown library {}", c.name, x)),
            None => Ok(()),
        }
    }

    /// bind instance `i` of scope `sc`; None: to the module of its name
    pub(super) fn config_bind(&mut self, sc: &ScopeRef, i: &ast::Inst) -> R<Option<Bound>> {
        if self.libs.active.is_empty() && self.libs.files.is_empty() || self.nested_units.contains(&i.mname) || self.chk.scope.is_some() {
            return Ok(None);
        }
        let path = hname(sc, &i.iname);
        let Some(k) = (0..self.libs.active.len()).filter(|&k| elab_sva::in_scope(&self.libs.active[k].root, &path)).max_by_key(|&k| self.libs.active[k].root.len()) else {
            if let Some(m) = self.modules.get(&i.mname) {
                self.libs.of_inst.insert(path, self.lib_of_file(m.loc));
            }
            return Ok(None);
        };
        let a = &self.libs.active[k];
        let (cfg, cscope) = (a.cfg.clone(), a.scope.clone());
        let parent = enclosing(&self.libs.of_inst, &sc.borrow().path).cloned().unwrap_or_else(|| a.lib.clone());
        // the clause for this instance
        let rel = format!("{}{}", a.cell, &path[a.root.len()..]);
        let find = |p: &str| cfg.rules.iter().position(|r| matches!(&r.target, ConfigTarget::Inst(x) if x.join(".") == p));
        let inst_rule = find(&rel).or_else(|| find(unindexed(&rel)));
        let mut inst_use = None;
        if let Some(r) = inst_rule {
            self.libs.used.insert((cfg.name.clone(), r));
            match &cfg.rules[r].act {
                ConfigAct::Liblist(l) => {
                    self.libs.lists.insert(path.clone(), l.clone());
                }
                u => inst_use = Some((u.clone(), cfg.rules[r].loc)),
            }
        }
        // the cell found by its name: in the libraries of a liblist, or in
        // the library of the cell the instance is in
        let own_list = matches!(inst_rule.map(|r| &cfg.rules[r].act), Some(ConfigAct::Liblist(_)));
        let cell_rule = |lib: Option<&str>| cfg.rules.iter().position(|r| matches!(&r.target, ConfigTarget::Cell(l, c) if *c == i.mname && l.as_deref() == lib));
        let plain = if own_list { None } else { cell_rule(None) };
        let list = match plain.map(|r| &cfg.rules[r].act) {
            Some(ConfigAct::Liblist(l)) => l.clone(),
            _ => enclosing(&self.libs.lists, &path).or(cfg.default.as_ref()).cloned().unwrap_or_else(|| vec![parent.clone()]),
        };
        let found = list.iter().find(|l| self.modules.contains_key(&cell_key(l, &i.mname))).cloned();
        let mut cell_use = None;
        let named = if own_list { None } else { found.as_deref().and_then(|l| cell_rule(Some(l))) };
        if let Some(r) = named.or(plain) {
            if inst_use.is_none() {
                self.libs.used.insert((cfg.name.clone(), r));
                if matches!(cfg.rules[r].act, ConfigAct::Use { .. }) {
                    cell_use = Some((cfg.rules[r].act.clone(), cfg.rules[r].loc));
                }
            }
        }
        let mut params = None;
        let (lib, cell) = match inst_use.or(cell_use) {
            Some((ConfigAct::Use { cell, params: ps, config }, l)) => {
                if let Some(ps) = ps {
                    let mut v = Vec::new();
                    for (n, e) in &ps {
                        let x = match e {
                            Some(e) => Some(self.config_param(&cscope, e)?),
                            None => None,
                        };
                        v.push((n.clone(), x));
                    }
                    params = Some(v);
                }
                match cell {
                    Some((clib, c)) if config => {
                        let Some(sub) = self.libs.configs.iter().find(|x| x.name == c && clib.as_ref().is_none_or(|l| *l == self.lib_of_file(x.loc))).cloned() else {
                            return err(l, format!("config {}: unknown config {}", cfg.name, c));
                        };
                        let [d] = sub.design.as_slice() else {
                            return err(l, format!("config {}: config {} has more than one design cell", cfg.name, c));
                        };
                        if self.libs.active.iter().filter(|a| elab_sva::in_scope(&a.root, &path)).count() > 100 {
                            return err(l, format!("config {} uses itself", c));
                        }
                        let m = self.config_root(&sub, d, Some(&path))?;
                        let lib = self.lib_of_file(m.loc);
                        return Ok(Some(Bound { key: cell_key(&lib, &d.1), params }));
                    }
                    Some((clib, c)) => {
                        let lib = clib.unwrap_or(parent);
                        if !self.modules.contains_key(&cell_key(&lib, &c)) {
                            return err(l, format!("config {}: no cell {} in library {}", cfg.name, c, lib));
                        }
                        (lib, c)
                    }
                    None => match found {
                        Some(l) => (l, i.mname.clone()),
                        None => return self.no_cell(i, &list, &cfg),
                    },
                }
            }
            _ => match found {
                Some(l) => (l, i.mname.clone()),
                None => return self.no_cell(i, &list, &cfg),
            },
        };
        self.libs.of_inst.insert(path, lib.clone());
        Ok(Some(Bound { key: cell_key(&lib, &cell), params }))
    }

    fn no_cell(&self, i: &ast::Inst, list: &[String], cfg: &ConfigDecl) -> R<Option<Bound>> {
        err(i.loc, format!("unknown module {} (config {} searches {})", i.mname, cfg.name, if list.is_empty() { "no library".to_string() } else { format!("the libraries {}", list.join(", ")) }))
    }

    fn config_param(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<OverrideVal> {
        if let AK::Type(dt) = &e.k {
            return Ok(OverrideVal::Type(self.resolve_type(sc, dt)?));
        }
        let x = self.expr(sc, e)?;
        let x = if x.real { x } else { self_det(x) };
        if self.eval_const(&x).is_err() || !pure(&x) {
            return err(e.loc, "a parameter value of a config must be constant");
        }
        Ok(OverrideVal::Val(x))
    }

    /// notes about the instance clauses that name no instance
    pub(super) fn configs_done(&mut self) {
        let mut seen = HashSet::new();
        for a in &self.libs.active {
            for (k, r) in a.cfg.rules.iter().enumerate() {
                if matches!(r.target, ConfigTarget::Inst(_)) && seen.insert((a.cfg.name.clone(), k)) && !self.libs.used.contains(&(a.cfg.name.clone(), k)) {
                    self.d.notes.push(format!("line {}: config {}: {} is not an instance", r.loc.line, a.cfg.name, r.target));
                }
            }
        }
    }
}
